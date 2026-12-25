//! Tonausgabe der Programme (A5): ein PCM-Strom (Stereo, [`RATE`] Hz,
//! 16 Bit) über einen sperrfreien Ringpuffer (ein Erzeuger, ein
//! Verbraucher) zur Plattform. Am Board mischt der Audio-Faden der Firmware
//! ihn zum Synthesizer des Desktops (I²S → ES8311), am PC liest ihn der
//! Test.
//!
//! Immer nur ein Programm spielt: [`belegen`] liefert den Strom dem
//! aufrufenden Prozess, solange kein anderer, noch laufender ihn hält.

use core::sync::atomic::{AtomicU32, Ordering};
use std::sync::OnceLock;

/// Abtastrate des Stroms (wie der Synthesizer der Firmware).
pub const RATE: u32 = 22_050;
/// Platz im Ring: 16 384 Stereo-Frames ≈ 0,74 s.
pub const FRAMES: usize = 1 << 14;
const KLICK_FRAMES: u32 = 960;
const KLICK_MASK: u32 = 1023;
const SCHALTER_KLICK: u32 = 1024;
const KLOPFEN: u32 = 2048;
const KLICK_ZUSTAND_MASK: u32 = KLICK_MASK | SCHALTER_KLICK | KLOPFEN;

/// Frames als `L | R << 16` (im Heap des Systems, am Board im PSRAM).
static PUFFER: OnceLock<Box<[AtomicU32]>> = OnceLock::new();
/// Geschriebene bzw. gelesene Frames (laufen über, Abstand ≤ FRAMES).
static SCHREIB: AtomicU32 = AtomicU32::new(0);
static LESE: AtomicU32 = AtomicU32::new(0);
/// Gespielte Frames insgesamt (Nachweis im Log).
static GESPIELT: AtomicU32 = AtomicU32::new(0);
/// PID des Programms, das den Strom hält (0 = frei).
static BESITZER: AtomicU32 = AtomicU32::new(0);
static KLICK: AtomicU32 = AtomicU32::new(0);
static KLICK_LAUTSTAERKE: AtomicU32 = AtomicU32::new(6);

/// Lautstärke der UI-Töne (0 bis 10).
pub fn klick_lautstaerke(wert: u8) {
    KLICK_LAUTSTAERKE.store(u32::from(wert.min(10)), Ordering::Relaxed);
}

/// Kurzen UI-Ton unabhängig vom exklusiven PCM-Strom auslösen.
pub fn klick() {
    klick_starten(0);
}

/// Kurzes mechanisches Schaltgeräusch mit zwei gedämpften Impulsen.
pub fn schalter_klick() {
    klick_starten(SCHALTER_KLICK);
}

pub fn klopfen() {
    klick_starten(KLOPFEN);
}

fn klick_starten(effekt: u32) {
    let mut state = KLICK.load(Ordering::Acquire);
    loop {
        let next = (state.wrapping_add(KLICK_ZUSTAND_MASK + 1) & !KLICK_ZUSTAND_MASK) | effekt | KLICK_FRAMES;
        match KLICK.compare_exchange_weak(state, next, Ordering::AcqRel, Ordering::Acquire) {
            Ok(_) => return,
            Err(current) => state = current,
        }
    }
}

fn klick_mischen(out: &mut [i16]) {
    let state = KLICK.load(Ordering::Acquire);
    let remaining = state & KLICK_MASK;
    let count = (out.len() / 2).min(remaining as usize);
    let volume = KLICK_LAUTSTAERKE.load(Ordering::Relaxed);
    for (i, frame) in out.chunks_exact_mut(2).take(count).enumerate() {
        let position = KLICK_FRAMES - remaining + i as u32;
        let sample = if state & KLOPFEN != 0 {
            let envelope = 640u32.saturating_sub(position);
            let phase = (position * 11) % 1024;
            let carrier = if phase < 512 { phase as i32 * 4 - 1024 } else { 3072 - phase as i32 * 4 };
            let body = carrier * envelope as i32 * volume as i32 / 800;
            let noise = position.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let attack = (noise ^ noise.rotate_left(13)) as i16 as i32
                * 32u32.saturating_sub(position) as i32 * volume as i32 / 6400;
            (body + attack).clamp(i16::MIN as i32, i16::MAX as i32) as i16
        } else if state & SCHALTER_KLICK != 0 {
            let envelope = if position < 160 { (160 - position) * 2 }
                else if (220..620).contains(&position) { (620 - position) / 2 }
                else { 0 };
            let noise = position.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let noise = (noise ^ noise.rotate_left(13)) as i16 as i32 / 4;
            (noise * envelope as i32 * volume as i32 / 3200) as i16
        } else {
            let envelope = (remaining - i as u32).min(110);
            let amplitude = (9000 * envelope * volume / 1100) as i16;
            if position % 54 < 27 { amplitude } else { -amplitude }
        };
        frame[0] = frame[0].saturating_add(sample);
        frame[1] = frame[1].saturating_add(sample);
    }
    // A concurrent touch restarts the effect; do not overwrite that newer request.
    let _ = KLICK.compare_exchange(
        state, (state & !KLICK_MASK) | (remaining - count as u32), Ordering::AcqRel, Ordering::Acquire,
    );
}

fn puffer() -> &'static [AtomicU32] {
    PUFFER.get_or_init(|| crate::kern_abschnitt(|| (0..FRAMES).map(|_| AtomicU32::new(0)).collect()))
}

/// Strom für das laufende Programm belegen. Liefert false, wenn ein
/// anderes, noch laufendes Programm ihn hält.
pub fn belegen() -> bool {
    let Some(ich) = crate::eigene_pid() else { return false };
    let alt = BESITZER.load(Ordering::Acquire);
    if alt == ich {
        return true;
    }
    let laeuft = alt != 0 && crate::liste().iter().any(|p| p.pid == alt && !p.endet);
    if laeuft {
        return false;
    }
    if BESITZER.compare_exchange(alt, ich, Ordering::AcqRel, Ordering::Acquire).is_err() {
        return false;
    }
    leeren();
    true
}

/// Strom freigeben (nur der Besitzer); Rest im Ring verworfen.
pub fn freigeben() {
    if let Some(ich) = crate::eigene_pid()
        && BESITZER.compare_exchange(ich, 0, Ordering::AcqRel, Ordering::Acquire).is_ok()
    {
        leeren();
    }
}

/// Noch nicht gespielte Frames verwerfen (Pause, Titelwechsel).
pub fn leeren() {
    LESE.store(SCHREIB.load(Ordering::Acquire), Ordering::Release);
}

/// Noch nicht gespielte Frames aus dem Ring zurücknehmen (Pause ohne
/// Sprung in der Datei); nur der Besitzer. Hängt sie an `aus` an.
pub fn zuruecknehmen(aus: &mut Vec<u32>) {
    if crate::eigene_pid().is_none_or(|p| BESITZER.load(Ordering::Acquire) != p) {
        return;
    }
    let Some(p) = PUFFER.get() else { return };
    loop {
        let l = LESE.load(Ordering::Acquire);
        let s = SCHREIB.load(Ordering::Acquire);
        let start = aus.len();
        for i in 0..s.wrapping_sub(l) {
            aus.push(p[(l.wrapping_add(i) as usize) % FRAMES].load(Ordering::Relaxed));
        }
        // der Verbraucher kann inzwischen weitergelesen haben: dann noch einmal
        if LESE.compare_exchange(l, s, Ordering::AcqRel, Ordering::Acquire).is_ok() {
            return;
        }
        aus.truncate(start);
    }
}

/// Belegter Platz im Ring (Frames, warten auf die Ausgabe).
pub fn belegt() -> usize {
    (SCHREIB.load(Ordering::Acquire).wrapping_sub(LESE.load(Ordering::Acquire)) as usize).min(FRAMES)
}

/// Freier Platz im Ring (Frames).
pub fn frei() -> usize {
    let belegt = SCHREIB.load(Ordering::Acquire).wrapping_sub(LESE.load(Ordering::Acquire)) as usize;
    FRAMES.saturating_sub(belegt)
}

/// Frames (`L | R << 16`) anhängen, so viele Platz haben; nur der Besitzer.
/// Liefert die Zahl der übernommenen Frames.
pub fn schreiben(frames: &[u32]) -> usize {
    if crate::eigene_pid().is_none_or(|p| BESITZER.load(Ordering::Acquire) != p) {
        return 0;
    }
    let p = puffer();
    let n = frames.len().min(frei());
    let s = SCHREIB.load(Ordering::Acquire);
    for (i, &f) in frames[..n].iter().enumerate() {
        p[(s.wrapping_add(i as u32) as usize) % FRAMES].store(f, Ordering::Relaxed);
    }
    // Z19: nur weitersetzen, wenn niemand dazwischen geschrieben hat – ein
    // endender alter Besitzer konnte sonst die Schreibstelle des neuen
    // zurücksetzen (Müll im Ring, `frei()` blieb 0)
    if SCHREIB.compare_exchange(s, s.wrapping_add(n as u32), Ordering::AcqRel, Ordering::Acquire).is_err() {
        return 0;
    }
    n
}

/// Verbraucher (Audio-Faden der Plattform): bis zu `out.len() / 2` Frames
/// zu `out` (Stereo, verschachtelt) dazumischen. Liefert die Zahl der
/// gemischten Frames; fehlende bleiben Stille.
pub fn dazumischen(out: &mut [i16]) -> usize {
    klick_mischen(out);
    let Some(p) = PUFFER.get() else { return 0 };
    let l = LESE.load(Ordering::Acquire);
    let vorrat = SCHREIB.load(Ordering::Acquire).wrapping_sub(l) as usize;
    let n = (out.len() / 2).min(vorrat);
    for i in 0..n {
        let f = p[(l.wrapping_add(i as u32) as usize) % FRAMES].load(Ordering::Relaxed);
        out[2 * i] = out[2 * i].saturating_add(f as u16 as i16);
        out[2 * i + 1] = out[2 * i + 1].saturating_add((f >> 16) as u16 as i16);
    }
    // nur vorrücken, wenn niemand inzwischen geleert hat
    let _ = LESE.compare_exchange(l, l.wrapping_add(n as u32), Ordering::AcqRel, Ordering::Acquire);
    GESPIELT.fetch_add(n as u32, Ordering::Relaxed);
    n
}

/// Tests: Ton, den [`lauschen`] statt des Rings liefert.
#[doc(hidden)]
pub static VORSPIELEN: std::sync::Mutex<Option<Vec<f32>>> = std::sync::Mutex::new(None);

/// Z96: Was gleich gespielt wird (Mitte aus links und rechts, −1 bis 1), ohne
/// etwas zu verbrauchen – von jedem Programm aus. false: zu wenig im Ring.
pub fn lauschen(aus: &mut [f32]) -> bool {
    #[cfg(not(target_os = "espidf"))]
    if let Some(v) = VORSPIELEN.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        aus.iter_mut().zip(v).for_each(|(a, v)| *a = *v);
        return true;
    }
    let Some(p) = PUFFER.get().filter(|_| belegt() >= aus.len()) else { return false };
    let l = LESE.load(Ordering::Acquire);
    for (i, a) in aus.iter_mut().enumerate() {
        let f = p[(l.wrapping_add(i as u32) as usize) % FRAMES].load(Ordering::Relaxed);
        *a = (f32::from(f as u16 as i16) + f32::from((f >> 16) as u16 as i16)) / 65536.0;
    }
    true
}

/// Insgesamt gespielte Frames.
pub fn gespielt() -> u32 {
    GESPIELT.load(Ordering::Relaxed)
}

/// Frame aus linkem und rechtem Wert.
pub fn frame(l: i16, r: i16) -> u32 {
    u32::from(l as u16) | u32::from(r as u16) << 16
}
