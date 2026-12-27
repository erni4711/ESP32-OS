//! Töne des Desktops: Probeton des Reglers, Wecker und Timer, Tastatur und
//! Mitteilungen (Z140). Programme fordern sie an, die Anzeigeschleife schickt
//! sie im nächsten Bild an den Synth.

use crate::konfig;
use core::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering::Relaxed};
use pudding_core::audio::{AudioCmd, Sfx};

/// Wecktöne (englisch, deutsch); der erste ist der frühere.
pub const NAMEN: [(&str, &str); 4] = [("Classic", "Klassisch"), ("Bells", "Glocken"), ("Harp", "Harfe"), ("Digital", "Digital")];
const WECKTOENE: [Sfx; NAMEN.len()] = [Sfx::Checkpoint, Sfx::Glocken, Sfx::Harfe, Sfx::Digital];

/// Gewählter Weckton (Index in [`NAMEN`]).
pub static WECKTON: AtomicU8 = AtomicU8::new(0);
/// Der Wecker beginnt leise und wird lauter.
pub static ANSCHWELLEN: AtomicBool = AtomicBool::new(false);
/// Ton beim Tippen auf der Bildschirmtastatur, bei Mitteilungen.
pub static TASTENTON: AtomicBool = AtomicBool::new(false);
pub static HINWEISTON: AtomicBool = AtomicBool::new(false);

const TASTE: u32 = 1;
const HINWEIS: u32 = 2;
const PROBE: u32 = 4;
static WUNSCH: AtomicU32 = AtomicU32::new(0);

/// Eine Taste der Bildschirmtastatur wurde gedrückt.
pub fn taste() {
    if TASTENTON.load(Relaxed) {
        WUNSCH.fetch_or(TASTE, Relaxed);
    }
}

/// Eine Mitteilung ist gekommen.
pub fn hinweis() {
    if HINWEISTON.load(Relaxed) {
        WUNSCH.fetch_or(HINWEIS, Relaxed);
    }
}

/// Den gewählten Weckton einmal hören.
pub fn weckton_probe() {
    WUNSCH.fetch_or(PROBE, Relaxed);
}

/// Der gewählte Weckton.
fn weckton() -> Sfx {
    WECKTOENE[usize::from(WECKTON.load(Relaxed)) % WECKTOENE.len()]
}

/// So lange ist es von einem Weckton zum nächsten (Glocken und Harfe klingen
/// länger aus).
pub fn abstand_ns() -> u64 {
    match weckton() {
        Sfx::Glocken | Sfx::Harfe => 1_800_000_000,
        _ => 1_000_000_000,
    }
}

/// So laut klingeln Wecker und Timer mindestens.
const WECKER_MIND: u8 = 3;

/// Lautstärke des `n`-ten Wecktons, wenn er leise beginnt: alle zwei Töne eine
/// Stufe mehr, bis zur eingestellten.
fn angeschwollen(v: u8, n: u32) -> u8 {
    v.min((1 + n / 2).min(10) as u8)
}

/// Was der Synth zuletzt bekam.
#[derive(Default)]
pub struct Toene {
    lautstaerke: Option<u8>,
    /// Wecktöne, seit es klingelt
    geklingelt: u32,
}

impl Toene {
    /// Lautstärke und angeforderte Töne an den Synth (je Bild einmal).
    pub fn schritt(&mut self, f: &mut dyn FnMut(AudioCmd)) {
        let voll = konfig::LAUTSTAERKE.load(Relaxed);
        let klingelt = crate::uhr::KLINGELN.load(Relaxed) != 0;
        if !klingelt {
            self.geklingelt = 0;
        }
        // (auch bei „Ton aus“ zu hören: Verschlafen ist schlimmer)
        let laut = voll.max(WECKER_MIND);
        let v = match klingelt {
            true if ANSCHWELLEN.load(Relaxed) => angeschwollen(laut, self.geklingelt),
            true => laut,
            false => voll,
        };
        if self.lautstaerke != Some(v) {
            self.lautstaerke = Some(v);
            f(AudioCmd::SfxVolume(v));
            f(AudioCmd::MusicVolume(v));
        }
        if konfig::TON_PROBE.swap(false, Relaxed) {
            f(AudioCmd::Sfx(Sfx::Cherry));
        }
        let w = WUNSCH.swap(0, Relaxed);
        for (bit, s) in [(TASTE, Sfx::Taste), (HINWEIS, Sfx::Hinweis), (PROBE, weckton())] {
            if w & bit != 0 {
                f(AudioCmd::Sfx(s));
            }
        }
        // Signalton der Uhr (Wecker/Timer, A3)
        if konfig::SIGNAL.swap(0, Relaxed) > 0 {
            f(AudioCmd::Sfx(weckton()));
            self.geklingelt += 1;
            kern::sys::debug_text(&format!("Ton: Signal der Uhr an den Synth (Lautstärke {v})"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schwillt_an_bis_zur_eingestellten() {
        let v: Vec<u8> = (0..14).map(|n| angeschwollen(6, n)).collect();
        assert_eq!(v, [1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 6, 6]);
        assert_eq!(angeschwollen(0, 9), 0);
        assert_eq!(angeschwollen(10, u32::MAX), 10);
    }

    /// Alles in einem Test: Die Merker gelten für den ganzen Desktop.
    #[test]
    fn befehle_an_den_synth() {
        fn runde(t: &mut Toene) -> Vec<AudioCmd> {
            let mut v = Vec::new();
            t.schritt(&mut |c| v.push(c));
            v
        }
        let mut t = Toene::default();
        konfig::LAUTSTAERKE.store(6, Relaxed);
        assert_eq!(runde(&mut t), [AudioCmd::SfxVolume(6), AudioCmd::MusicVolume(6)]);
        // ausgeschaltet: still
        taste();
        hinweis();
        assert_eq!(runde(&mut t), []);
        TASTENTON.store(true, Relaxed);
        HINWEISTON.store(true, Relaxed);
        taste();
        taste();
        hinweis();
        assert_eq!(runde(&mut t), [AudioCmd::Sfx(Sfx::Taste), AudioCmd::Sfx(Sfx::Hinweis)]);
        TASTENTON.store(false, Relaxed);
        HINWEISTON.store(false, Relaxed);
        // Wecker: erst leise, danach wieder die eingestellte Lautstärke
        WECKTON.store(2, Relaxed);
        ANSCHWELLEN.store(true, Relaxed);
        crate::uhr::KLINGELN.store(1, Relaxed);
        konfig::SIGNAL.store(1, Relaxed);
        assert_eq!(runde(&mut t), [AudioCmd::SfxVolume(1), AudioCmd::MusicVolume(1), AudioCmd::Sfx(Sfx::Harfe)]);
        konfig::SIGNAL.store(1, Relaxed);
        assert_eq!(runde(&mut t), [AudioCmd::Sfx(Sfx::Harfe)]);
        assert_eq!(runde(&mut t), [AudioCmd::SfxVolume(2), AudioCmd::MusicVolume(2)]);
        crate::uhr::KLINGELN.store(0, Relaxed);
        assert_eq!(runde(&mut t), [AudioCmd::SfxVolume(6), AudioCmd::MusicVolume(6)]);
        ANSCHWELLEN.store(false, Relaxed);
        // Ton aus: Der Wecker ist trotzdem zu hören
        konfig::LAUTSTAERKE.store(0, Relaxed);
        crate::uhr::KLINGELN.store(1, Relaxed);
        assert_eq!(runde(&mut t), [AudioCmd::SfxVolume(3), AudioCmd::MusicVolume(3)]);
        crate::uhr::KLINGELN.store(0, Relaxed);
        assert_eq!(runde(&mut t), [AudioCmd::SfxVolume(0), AudioCmd::MusicVolume(0)]);
        konfig::LAUTSTAERKE.store(6, Relaxed);
        assert_eq!(runde(&mut t), [AudioCmd::SfxVolume(6), AudioCmd::MusicVolume(6)]);
        WECKTON.store(0, Relaxed);
        weckton_probe();
        assert_eq!(runde(&mut t), [AudioCmd::Sfx(Sfx::Checkpoint)]);
    }
}
