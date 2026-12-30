//! Doom als Spiel der Konsole: doomgeneric (Chocolate Doom, GPL-2) mit der
//! Shareware-WAD, Bild als vergrössertes Palettenbild in der Mitte (4:3),
//! Touch-Steuerung ([`steuerung`]), Ton über den eigenen Mischer
//! ([`klang`]), FPS-Anzeige wie in jedem Spiel der Konsole.
//!
//! Doom läuft im Takt seiner Tics (35 je Sekunde): Ein Bild der Konsole (je
//! Bildwechsel) ruft `doomgeneric_Tick` nur, wenn ein neuer Tic fällig ist –
//! sonst zeichnet Doom dieselbe Welt ein Stück weiter (zwischenbild.c).

pub mod autopilot;
pub mod ffi;
pub mod klang;
pub mod musik;
pub mod opl;
pub mod steuerung;

use core::ffi::c_char;
use ffi::{BREITE, HOEHE};
use konsole::{Spiel, SpielId, Wechsel, ui};
use pudding_core::app::{FrameData, Perf};
use pudding_core::audio::AudioCmd;
use pudding_core::gfx::{Canvas, hex};
use pudding_core::input::Input;
use pudding_core::nativ;
use pudding_core::taktwahl::Stufe;
use std::sync::atomic::Ordering::Relaxed;
use steuerung::{BILD, Modus, Steuerung, taste};

pub use ffi::{BREITE as BILD_BREITE, HOEHE as BILD_HOEHE, bild_platz, nur_lesen, verhindert};
pub use klang::DoomKlang;

/// Raster der Konsole.
pub const W: usize = 640;
pub const H: usize = 360;
/// Dooms Bild (320×200 mit hohen Punkten) auf 4:3 gestreckt.
pub const SZENE: (usize, usize) = (320, 240);

pub struct Doom {
    st: Steuerung,
    modus: Modus,
    letzter_tic: i32,
    /// Bruchteil einer Millisekunde, den Dooms Uhr noch nicht kennt.
    rest_ms: f32,
    /// Doom-Bilder je Sekunde (gemessen über ~0,5 s Doom-Zeit).
    fps: f32,
    /// Tic am Anfang des Messfensters.
    fps_tic: i32,
    fps_bilder: u32,
    name_getippt: bool,
    pal: [u16; 256],
    autopilot: Option<autopilot::Autopilot>,
    /// So viele Bildwechsel ist jedes Bild zu sehen.
    teiler: u32,
}

/// Zwischen zwei Tics gleitet das Bild (35 Tics je Sekunde, 60 bis 66
/// Bildwechsel). Vergleich am Board: `ESP32OS_DOOM_GLATT=0` beim Bauen.
fn zwischenbilder() -> bool {
    option_env!("ESP32OS_DOOM_GLATT") != Some("0")
}

/// Doom-Palette → RGB565.
fn palette() -> [u16; 256] {
    let mut p = [0u16; 256];
    // SAFETY: `colors` ist ein festes C-Feld; Doom schreibt es nur während
    // `doomgeneric_Tick` auf demselben Kern.
    let c = unsafe { &*core::ptr::addr_of!(ffi::colors) };
    for (o, &v) in p.iter_mut().zip(c) {
        let (r, g, b) = ((v >> 16) & 0xFF, (v >> 8) & 0xFF, v & 0xFF);
        *o = (((r & 0xF8) << 8) | ((g & 0xFC) << 3) | (b >> 3)) as u16;
    }
    p
}

impl Doom {
    /// Startet Doom (einmal je Programmlauf): `wad` = DOOM1.WAD im Speicher,
    /// `ordner` = Ordner für Konfiguration und Spielstände (mit „/“ am Ende).
    /// Lädt die WAD und zeigt das erste Bild – dauert einen Moment.
    pub fn starten(wad: &'static [u8], ordner: &str) -> Self {
        ffi::einrichten(wad, ordner);
        let args: Vec<*mut c_char> = ["doom", "-iwad", "doom1.wad"]
            .iter()
            .map(|a| std::ffi::CString::new(*a).expect("Argument").into_raw())
            .chain([core::ptr::null_mut()])
            .collect();
        let argv = Box::leak(args.into_boxed_slice());
        // SAFETY: argv bleibt für immer gültig (Doom merkt sich die Zeiger).
        unsafe {
            ffi::doomgeneric_Create(3, argv.as_mut_ptr());
            ffi::DG_Einstellen();
            // (der Speichertest beginnt im Titel und sichert selbst)
            if option_env!("DOOM_SPEICHERTEST").is_none() {
                ffi::DG_AutoLaden();
            }
        }
        // SAFETY: reine Abfrage.
        let tic = unsafe { ffi::I_GetTime() };
        Self {
            st: Steuerung::new(),
            modus: Modus::Zwischen,
            letzter_tic: tic,
            rest_ms: 0.0,
            fps: 0.0,
            fps_tic: tic,
            fps_bilder: ffi::gemeinsam().bilder,
            name_getippt: false,
            pal: palette(),
            autopilot: None,
            teiler: 1,
        }
    }

    /// Messlauf: Doom spielt sich selbst (siehe [`autopilot`]).
    pub fn autopilot(&mut self) {
        self.autopilot = Some(autopilot::Autopilot::default());
    }

    /// Aktueller Modus (Spiel, Menü, …).
    pub fn modus(&self) -> Modus {
        self.modus
    }

    fn taste(&mut self, unten: bool, k: u8) {
        ffi::gemeinsam().tasten.push_back((unten, k));
    }

    fn druecken(&mut self, k: u8) {
        self.taste(true, k);
        self.taste(false, k);
    }

    /// Spielstand benennen: leerer Name → Episode/Karte eintippen, dann
    /// bestätigen (ein Tipp auf den Platz speichert sofort).
    fn name_eingeben(&mut self) {
        if self.modus != Modus::Name {
            self.name_getippt = false;
            return;
        }
        if self.name_getippt {
            return;
        }
        self.name_getippt = true;
        // SAFETY: reine Abfragen.
        if unsafe { ffi::DG_SpeicherNameLeer() } != 0 {
            let l = unsafe { ffi::DG_Level() };
            let name = format!("e{}m{}", l / 10, l % 10);
            for b in name.bytes() {
                self.druecken(b);
            }
        }
        self.druecken(taste::ENTER);
    }
}

impl Spiel for Doom {
    fn update(&mut self, input: &Input, dt: f32) -> Wechsel {
        // Dooms Uhr zählt die Bildwechsel des Displays, nicht die schwankende
        // Zeit der CPU – sonst wären die Zwischenbilder ungleich weit.
        self.rest_ms += dt * 1000.0;
        ffi::ZEIT_MS.fetch_add(self.rest_ms as u32, Relaxed);
        self.rest_ms = self.rest_ms.fract();
        // SAFETY: reine Abfrage.
        self.modus = Modus::aus_c(unsafe { ffi::DG_Modus() });
        let bot = self.autopilot.as_mut().map(|a| a.schritt(self.modus, dt));
        let a = self.st.update(bot.as_ref().unwrap_or(input), self.modus, dt);
        for (unten, k) in a.tasten {
            self.taste(unten, k);
        }
        for (x, y) in a.tipps {
            match self.modus {
                // SAFETY: Doom läuft auf diesem Kern, nicht gleichzeitig.
                Modus::Menue => match unsafe { ffi::DG_MenueTipp(x, y) } {
                    1 => self.druecken(taste::ENTER),
                    2 => self.druecken(taste::LINKS),
                    3 => self.druecken(taste::RECHTS),
                    _ => {}
                },
                Modus::Meldung => self.druecken(taste::ENTER),
                _ => {}
            }
        }
        self.name_eingeben();

        // Neuer Tic fällig? Sonst ein Bild dazwischen.
        // SAFETY: reine Abfrage.
        let (tic, ms) = unsafe { (ffi::I_GetTime(), ffi::I_GetTimeMS()) };
        // Wie weit der laufende Tic ist: So weit zwischen dem vorigen und dem
        // letzten Stand zeichnet Doom (zwischenbild.c).
        let anteil = ((ms as u32).wrapping_mul(35) % 1000) as f32 + self.rest_ms * 35.0;
        // SAFETY: setzt nur einen Wert (Doom-Kern).
        unsafe { ffi::DG_Anteil(if zwischenbilder() { (anteil * 65.536).min(65535.0) as i32 } else { 65536 }) };
        if tic != self.letzter_tic {
            self.letzter_tic = tic;
            if self.modus == Modus::Spiel {
                let (dx, dy) = (self.st.dreh_nehmen(), self.st.lauf());
                // SAFETY: Doom-Ereignis auf dem Doom-Kern.
                unsafe { ffi::DG_Maus(dx, dy) };
            } else {
                // SAFETY: setzt nur den Laufwert (Doom-Kern).
                unsafe { ffi::DG_Lauf(0) };
            }
            // SAFETY: Doom läuft nur hier (Spiel-Kern).
            unsafe { ffi::doomgeneric_Tick() };
            // Entwicklungs-Build: Speichern während des Spiels (Flash-Sperre)
            if option_env!("DOOM_SPEICHERTEST").is_some() {
                // SAFETY: Doom-Zustand auf dem Doom-Kern, zwischen zwei Tics.
                unsafe { ffi::DG_Speichertest(tic) };
            }
            self.pal = palette();
        } else if zwischenbilder() {
            // SAFETY: wie oben; zeichnet nur, der Spielstand bleibt.
            unsafe { ffi::DG_Zwischenbild() };
        }

        let (bilder, beendet) = {
            let g = ffi::gemeinsam();
            (g.bilder, g.beendet)
        };
        // Gezählt über eine halbe Sekunde in Tics (35 je Sekunde).
        let vergangen = tic.wrapping_sub(self.fps_tic);
        if vergangen >= 18 {
            self.fps = bilder.wrapping_sub(self.fps_bilder) as f32 * 35.0 / vergangen as f32;
            self.fps_bilder = bilder;
            self.fps_tic = tic;
        }
        if beendet { Wechsel::Starte(SpielId::Konsole) } else { Wechsel::Bleiben }
    }

    fn render_size(&self) -> (usize, usize) {
        if nativ::panel().is_some() { SZENE } else { (W, H) }
    }

    fn touch_raster(&self) -> (u16, u16) {
        (W as u16, H as u16)
    }

    /// Jeder Bildwechsel; schafft Doom das nicht, jeder zweite – die Welt
    /// gleitet auch dann gleichmässig (Zwischenbilder).
    fn stufen(&self, _panel: (usize, usize)) -> Vec<Stufe> {
        [1, 2].map(|teiler| Stufe::neu(SZENE.0, SZENE.1, teiler)).to_vec()
    }

    fn stufe(&mut self, s: Stufe) {
        self.teiler = s.teiler;
    }

    fn bildrate_teiler(&self) -> u32 {
        self.teiler
    }

    fn bild(&mut self, fd: &mut FrameData, _perf: &Perf) {
        let st = &self.st;
        let fps = self.fps;
        let mut anzeigen = |c: &mut Canvas| {
            ui::bild_kanten(c, ui::bild_im_raster(BILD, SZENE), hex(0x2A2026));
            st.zeichne(c);
            ui::fps_mit_ziel(c, fps, 35.0, ui::FPS_X);
        };
        // In Displaypunkten geht Dooms Bild in einem Schritt auf den Schirm
        // (PPA ×3 bzw. ×2): schärfer als erst auf 480×360 gemittelt und dann
        // verdoppelt, und ein Drittel der Arbeit.
        let ziel = if let Some((_, hoch)) = nativ::panel() {
            fd.flach(SZENE.0, SZENE.1, &|_| 0, &mut |_| {});
            fd.overlay_raster(W, H, &mut anzeigen);
            fd.balken(&|y| rand_farbe(y * H / hoch));
            (0, 0, SZENE.0 as i32, SZENE.1 as i32)
        } else {
            fd.flach(W, H, &rand_farbe, &mut anzeigen);
            BILD
        };
        // SAFETY: Doom schreibt den Puffer nur in `doomgeneric_Tick` (gleicher Kern).
        let px = unsafe { core::slice::from_raw_parts(ffi::DG_ScreenBuffer, BREITE * HOEHE) };
        let nummer = ffi::gemeinsam().bilder as u64;
        fd.palettenbild(px, BREITE, HOEHE, &self.pal, ziel, nummer);
    }

    fn ton(&mut self, _f: &mut dyn FnMut(AudioCmd)) {}

    fn speichern(&mut self) -> Option<Vec<u8>> {
        None
    }

    fn eigene_fps(&self) -> bool {
        true
    }

    fn beenden(&mut self) {
        // SAFETY: Doom läuft auf diesem Kern und steht zwischen zwei Tics;
        // schreibt default.cfg und den eigenen Platz fürs Weiterspielen.
        unsafe {
            ffi::M_SaveDefaults();
            if option_env!("DOOM_SPEICHERTEST").is_none() {
                ffi::DG_AutoSichern();
            }
        }
    }
}

/// Hintergrund der Ränder neben dem Doom-Bild: dunkler Verlauf.
fn rand_farbe(y: usize) -> u16 {
    let t = y as u32 * 12 / H as u32;
    let (r, g, b) = (10 + t, 8 + t / 2, 12 + t / 2);
    (((r & 0xF8) << 8) | ((g & 0xFC) << 3) | (b >> 3)) as u16
}

/// Z21: WAD vollständig? (liegt in `konsole`, weil das OS die WAD schon vor
/// dem Wechsel ins Doom-Programm lädt und prüft)
pub use konsole::spieldaten::wad_gueltig;

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    /// Ganzer Ablauf mit der echten WAD (falls vorhanden): Titel → Menü per
    /// Tipp → neues Spiel → laufen, schiessen. Ein Test: Doom gibt es nur
    /// einmal je Prozess.
    #[test]
    fn z21_abgeschnittene_wad_wird_erkannt() {
        // kleine WAD: zwei Lumps, Verzeichnis am Ende
        let mut w = b"IWAD".to_vec();
        w.extend(2i32.to_le_bytes());
        w.extend(20i32.to_le_bytes());
        w.extend([1u8; 8]);
        for (pos, groesse) in [(12i32, 8i32), (20, 0)] {
            w.extend(pos.to_le_bytes());
            w.extend(groesse.to_le_bytes());
            w.extend(*b"LUMP\0\0\0\0");
        }
        assert!(wad_gueltig(&w));
        assert!(!wad_gueltig(&w[..w.len() - 1]), "Verzeichnis abgeschnitten");
        let mut lump = w.clone();
        lump[20..24].copy_from_slice(&100i32.to_le_bytes());
        assert!(!wad_gueltig(&lump), "Lump hinter dem Ende");
        let mut neg = w.clone();
        neg[4..8].copy_from_slice(&(-1i32).to_le_bytes());
        assert!(!wad_gueltig(&neg), "negative Anzahl");
        assert!(!wad_gueltig(b"PWAD\0\0\0\0\0\0\0\0"));
        // die echte Shareware-WAD (falls da): ganz gültig, gekürzt nicht
        if let Ok(echt) = std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("wad/DOOM1.WAD")) {
            assert!(wad_gueltig(&echt));
            assert!(!wad_gueltig(&echt[..echt.len() / 2]));
        }
    }

    #[test]
    fn doom_startet_und_laesst_sich_per_touch_bedienen() {
        let _allein = musik::ALLEIN.lock().unwrap_or_else(|e| e.into_inner());
        let pfad = Path::new(env!("CARGO_MANIFEST_DIR")).join("wad/DOOM1.WAD");
        let Ok(wad) = std::fs::read(&pfad) else {
            eprintln!("DOOM1.WAD fehlt ({}) – Test übersprungen", pfad.display());
            return;
        };
        let ordner = std::env::temp_dir().join("doom_konsole_test/");
        let _ = std::fs::remove_dir_all(&ordner);
        std::fs::create_dir_all(&ordner).unwrap();
        let mut d = Doom::starten(Box::leak(wad.into_boxed_slice()), ordner.to_str().unwrap());
        let dt = 1.0 / 55.0;
        let schritt = |d: &mut Doom, i: Input, n: usize| {
            for _ in 0..n {
                d.update(&i, dt);
            }
        };
        schritt(&mut d, Input::default(), 55);
        assert_eq!(d.modus(), Modus::Zwischen, "Titel/Demo");
        assert!(d.fps > 30.0 && d.fps < 37.0, "Doom zeichnet ~35 Bilder/s ({})", d.fps);
        // Antippen: Menü geht auf.
        schritt(&mut d, Input::touch_at(320, 180), 1);
        schritt(&mut d, Input::default(), 20);
        assert_eq!(d.modus(), Modus::Menue);
        // „New Game“ (erster Eintrag, Doom-y 64..80 → Raster-y ~124).
        for _ in 0..3 {
            schritt(&mut d, Input::touch_at(320, 128), 1);
            schritt(&mut d, Input::default(), 20);
        }
        assert_eq!(d.modus(), Modus::Spiel, "Episode und Schwierigkeit gewählt");
        schritt(&mut d, Input::default(), 40);
        let mut fd = FrameData::new();
        d.bild(&mut fd, &Perf::default());
        // Z21: Lauftempo per Knüppel hängt nicht am Maus-Regler
        unsafe extern "C" {
            static mut mouseSensitivity: core::ffi::c_int;
        }
        let mut tempo = Vec::new();
        for regler in [0, 9] {
            // SAFETY: Doom läuft nur in diesem Faden.
            unsafe { mouseSensitivity = regler };
            schritt(&mut d, Input::touch_at(150, 250), 2);
            schritt(&mut d, Input::touch_at(150, 180), 6);
            // SAFETY: reine Abfrage.
            tempo.push(unsafe { ffi::DG_LetzterVorwaerts() });
            schritt(&mut d, Input::default(), 6);
        }
        assert!(tempo[0] > 0, "Knüppel nach oben läuft vorwärts ({tempo:?})");
        assert_eq!(tempo[0], tempo[1], "gleiches Tempo bei Maus-Regler 0 und 9");
        // SAFETY: reine Abfrage.
        assert_eq!(unsafe { ffi::DG_LetzterVorwaerts() }, 0, "losgelassen: steht");
    }
}
