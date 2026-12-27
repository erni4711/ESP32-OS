//! Messung bei Bedarf (`INVENTUR=8`: Massstab 2 wie am Waveshare,
//! `INVENTUR=5`: 5/4 wie am Guition): Was liegt dort
//! im Speicher des Systems, wenn nur der Desktop offen ist, und was bleibt
//! nach dem Schliessen von Programmen zurück? Gezählt wird jede Belegung mit
//! ihrem Aufrufstapel (rohe Adressen, erst am Ende aufgelöst).
#![cfg(all(windows, target_pointer_width = "64"))]
mod rollen_gemeinsam;

use kern::KernAlloc;
use kern::mass::Mass;
use rollen_gemeinsam::Geraet;
use std::cell::UnsafeCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

#[global_allocator]
static A: KernAlloc = KernAlloc;

const TIEFE: usize = 30;
type Stapel = [usize; TIEFE];

/// Feste Tafel statt einer Tabelle, die wächst: Hier drin wird nichts belegt
/// und nichts gesperrt, was ein anderer Faden halten könnte.
const PLAETZE: usize = 1 << 16;
struct Tafel(UnsafeCell<[(usize, usize, Stapel); PLAETZE]>);
// SAFETY: Zugriff nur mit `ZU`.
unsafe impl Sync for Tafel {}
static TAFEL: Tafel = Tafel(UnsafeCell::new([(0, 0, [0; TIEFE]); PLAETZE]));
static ZU: AtomicBool = AtomicBool::new(false);
static OHNE_PLATZ: AtomicUsize = AtomicUsize::new(0);

fn mit_tafel<R>(f: impl FnOnce(&mut [(usize, usize, Stapel); PLAETZE]) -> R) -> R {
    while ZU.swap(true, Ordering::Acquire) {
        std::thread::yield_now();
    }
    // SAFETY: `ZU` gehört jetzt diesem Faden.
    let r = f(unsafe { &mut *TAFEL.0.get() });
    ZU.store(false, Ordering::Release);
    r
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn RtlCaptureStackBackTrace(weg: u32, n: u32, ziel: *mut usize, summe: *mut u32) -> u16;
    fn GetCurrentProcess() -> isize;
}
#[link(name = "dbghelp")]
unsafe extern "system" {
    fn SymInitialize(p: isize, pfad: *const u8, laden: i32) -> i32;
    fn SymFromAddr(p: isize, a: u64, versatz: *mut u64, s: *mut Symbol) -> i32;
}
#[repr(C)]
struct Symbol {
    groesse: u32,
    _a: [u32; 7],
    _modul: u64,
    _b: [u32; 2],
    _wert: u64,
    _adresse: u64,
    _c: [u32; 3],
    laenge: u32,
    hoechstens: u32,
    name: [u8; 1024],
}

/// Plätze für die Adresse `p` der Reihe nach (1 = einmal belegt, wieder frei).
fn plaetze(p: usize) -> impl Iterator<Item = usize> {
    (0..4096).map(move |i| ((p >> 4).wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 40).wrapping_add(i) % PLAETZE)
}

fn beobachter(p: *mut u8, n: usize, belegt: bool) {
    let p = p as usize;
    let mut s = [0; TIEFE];
    if belegt {
        // SAFETY: Platz für TIEFE Adressen.
        unsafe { RtlCaptureStackBackTrace(3, TIEFE as u32, s.as_mut_ptr(), std::ptr::null_mut()) };
    }
    mit_tafel(|t| {
        if belegt {
            match plaetze(p).find(|&i| t[i].0 <= 1) {
                Some(i) => t[i] = (p, n, s),
                None => _ = OHNE_PLATZ.fetch_add(1, Ordering::Relaxed),
            }
        } else if let Some(i) = plaetze(p).take_while(|&i| t[i].0 != 0).find(|&i| t[i].0 == p) {
            t[i].0 = 1;
        }
    });
}

/// Namen der eigenen Funktionen im Stapel, die innerste zuerst.
fn ort(s: &Stapel) -> String {
    let mut namen = Vec::new();
    for &a in s.iter().take_while(|&&a| a != 0) {
        let mut y = Symbol { groesse: 88, _a: [0; 7], _modul: 0, _b: [0; 2], _wert: 0, _adresse: 0, _c: [0; 3], laenge: 0, hoechstens: 1000, name: [0; 1024] };
        let mut v = 0;
        // SAFETY: Struktur nach dbghelp.h, Platz für 1000 Zeichen.
        if unsafe { SymFromAddr(GetCurrentProcess(), a as u64 - 1, &mut v, &mut y) } == 0 {
            continue;
        }
        let n = String::from_utf8_lossy(&y.name[..(y.laenge as usize).min(1000)]).to_string();
        if ["kern::", "desktop::", "kolibri::"].iter().any(|k| n.contains(k)) && !n.contains("kern::alloc") {
            namen.push(n);
        }
    }
    namen.truncate(5);
    namen.join(" < ")
}

fn liste(was: &str, ab: usize) {
    let mut v: Vec<(usize, Stapel)> = Vec::with_capacity(PLAETZE);
    mit_tafel(|t| v.extend(t.iter().filter(|b| b.0 > 1).map(|b| (b.1, b.2))));
    assert_eq!(OHNE_PLATZ.load(Ordering::Relaxed), 0, "Tafel voll");
    let summe: usize = v.iter().map(|b| b.0).sum();
    println!("\n== {was}: {} KB in {} Blöcken, Fenster {:?}, laut Kern {} KB", summe / 1024, v.len(), kern::fenster::fensterpuffer(), kern::system_belegt() / 1024);
    let mut je: HashMap<(String, usize), usize> = HashMap::new();
    for (n, s) in &v {
        let g = if *n >= ab { *n } else { 0 };
        *je.entry((ort(s), g)).or_default() += if g == 0 { *n } else { 1 };
    }
    let mut z: Vec<(usize, String)> = je.into_iter().map(|((o, g), k)| if g == 0 { (k, format!("kleine | {o}")) } else { (g * k, format!("{k} × {g} | {o}")) }).collect();
    z.sort_by_key(|z| std::cmp::Reverse(z.0));
    for (n, o) in z.iter().take(45).filter(|z| z.0 >= 8 * 1024) {
        println!("{:>6} KB  {o}", n / 1024);
    }
}

#[test]
fn inventur() {
    let mass = match std::env::var("INVENTUR").as_deref() {
        Err(_) => return,
        Ok("5") => Mass::FUENF_VIERTEL,
        Ok(_) => Mass::ZWEI,
    };
    kern::SPUR_BEOBACHTER.set(beobachter).unwrap();
    kern::spur_starten();
    // wie am Gerät: Bewegung an, das Bild des Startmenüs vorgezeichnet
    kern::fenster::BEWEGUNG.store(true, Ordering::Relaxed);
    desktop::startmenue::VORZEICHNEN.store(true, Ordering::Relaxed);
    // wie ausgeliefert: Glas, erstes Bild, Widgets, Insel
    let mut d = Geraet::neu("inventur", mass, |w| std::fs::write(w.join("settings/esp32os.ini"), "[system]\nsetup=1\nlanguage=de\nmotion=1\n").unwrap());
    d.ruhe(3000);
    let pfad = format!("{}\0", std::env::current_exe().unwrap().parent().unwrap().display());
    // SAFETY: einmal je Prozess, der Pfad endet mit 0.
    unsafe { SymInitialize(GetCurrentProcess(), pfad.as_ptr(), 1) };
    liste("Desktop bereit", 16 * 1024);
    for name in ["einstellungen", "dateimanager", "musik", "meshtastic", "kalender"] {
        let pid = d.starten(name, "");
        let offen = kern::system_belegt() / 1024;
        d.beenden(pid);
        for _ in 0..4 {
            kern::aufraeumen();
            d.ruhe(100);
        }
        println!("{name}: offen {offen} KB, danach {} KB", kern::system_belegt() / 1024);
    }
    d.ruhe(3000);
    liste("nach fünf Programmen", 16 * 1024);
}
