//! Quake als Spiel der Konsole: quakegeneric (WinQuake, GPL-2) mit der
//! Shareware-Episode, Bild 320×240 als vergrössertes Palettenbild (4:3) in
//! der Mitte, Touch-Steuerung ([`steuerung`]), Ton über den WinQuake-Mischer
//! ([`klang`]); für Messläufe ein Autopilot ([`autopilot`]).

pub mod autopilot;
pub mod ffi;
pub mod klang;
pub mod steuerung;

use autopilot::Autopilot;
use core::ffi::c_char;
use ffi::{BREITE, HOEHE};
pub use ffi::{Pak, befehl, beim_beenden, beim_bericht, beim_fehler, fehlermeldung, nur_lesen, verhindert};
use konsole::{Spiel, SpielId, Stufe, Wechsel, ui};
use pudding_core::app::{FrameData, Perf};
use pudding_core::audio::AudioCmd;
use pudding_core::gfx::{Canvas, hex};
use pudding_core::input::Input;
use pudding_core::nativ;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use steuerung::{BILD, Modus, Steuerung};

pub use klang::QuakeKlang;

pub const W: usize = 640;
pub const H: usize = 360;
/// Quakes Bild, 4:3.
pub const SZENE: (usize, usize) = (BREITE, HOEHE);

/// Einstellungen für die Touch-Steuerung (Achsen des Knüppels, Maus-Blick)
/// – bei jedem Start.
const EINSTELLUNGEN: &str = "joystick 1\njoyadvanced 1\njoyadvaxisx 3\njoyadvaxisy 1\n\
joyforwardsensitivity -1\njoysidesensitivity 1\njoyadvancedupdate\n+mlook\nlookspring 0\n";

/// Vorgaben, die der Nutzer im Optionsmenü ändern kann (immer rennen,
/// Empfindlichkeit, Lautstärke, Helligkeit). Z21: nur beim ersten Start
/// (ohne config.cfg) – vorher setzten sie die gesicherten Werte bei jedem
/// Start zurück.
const VORGABEN: &str = "cl_forwardspeed 400\ncl_backspeed 400\ncl_sidespeed 350\nsensitivity 5\nvolume 0.8\ngamma 0.8\n";

/// Spielstand fürs Weiterspielen nach der Home-Taste (das Menü zeigt nur
/// s0–s11) und wie er beim Laden heisst: Bringt er Quake zum Absturz, beginnt
/// der nächste Start mit der Vorführung statt wieder hier.
const AUTO: &str = "id1/auto.sav";
const AUTO_LAEDT: &str = "id1/auto_laedt.sav";
/// Dorthin sichert Quake; gültig ist der Stand erst, wenn er ganz ist
/// ([`stand_austauschen`]).
const AUTO_NEU: &str = "id1/auto_neu.sav";
const KONFIG: &str = "id1/config.cfg";

/// Fertig geschrieben? Ein Stand endet mit der Klammer des letzten Objekts,
/// die Einstellungen mit einem Anführungszeichen.
fn ganz(datei: &Path, ende: &[u8]) -> bool {
    std::fs::read(datei).is_ok_and(|d| d.trim_ascii_end().ends_with(ende))
}

fn stand_ganz(datei: &Path) -> bool {
    ganz(datei, b"}")
}

/// `neu` gelten lassen, wenn es ganz ist. Sonst bleibt `ziel`, wie es ist.
fn austauschen(neu: &Path, ziel: &Path, ende: &[u8]) {
    if ganz(neu, ende) {
        // (auf der FAT-Partition ersetzt das Umbenennen nichts)
        let _ = std::fs::remove_file(ziel);
        let _ = std::fs::rename(neu, ziel);
    } else {
        let _ = std::fs::remove_file(neu);
    }
}

/// Den eben gesicherten Stand gelten lassen. (Nicht ganz: tot, Auswertung
/// oder Speicher voll.)
fn stand_austauschen(ordner: &Path) {
    austauschen(&ordner.join(AUTO_NEU), &ordner.join(AUTO), b"}");
}

/// Quake schreibt neben die alte Datei und tauscht dann aus
/// (`Host_Austauschen` in host.c). Fiel dabei der Strom aus: zu Ende bringen.
fn unterbrochenes_austauschen(ordner: &Path) {
    let eins = |name: &str, ende: &[u8]| austauschen(&ordner.join(format!("{name}.neu")), &ordner.join(name), ende);
    for i in 0..12 {
        eins(&format!("id1/s{i}.sav"), b"}");
    }
    eins(AUTO_NEU, b"}");
    eins(KONFIG, b"\"");
}

/// Startet einen Thread mit grossem Stapel und führt `f` darin aus (Board:
/// Stapel im PSRAM). Quake legt in einigen Funktionen über 100 KB lokal an
/// und verschachtelt sie (~250 KB beim Zeichnen).
pub type Starter = fn(Box<dyn FnOnce() + Send + 'static>);

/// Standard (PC): Thread mit 4 MB Stapel.
fn std_starter(f: Box<dyn FnOnce() + Send + 'static>) {
    std::thread::Builder::new().name("quake".into()).stack_size(4 << 20).spawn(f).expect("Quake-Thread");
}

/// Stapelgrösse, die ein [`Starter`] mindestens bereitstellen soll.
pub const STAPEL: usize = 512 * 1024;

pub struct Quake {
    st: Steuerung,
    modus: Modus,
    pal: [u16; 256],
    /// Quake läuft ganz im eigenen Thread: Auftrag (Zeitschritt) hin,
    /// Fertigmeldung zurück – nie gleichzeitig mit der Bildschleife.
    auftrag: SyncSender<f64>,
    fertig: Receiver<()>,
    autopilot: Option<Autopilot>,
    ordner: PathBuf,
    /// Karte, deren Anfang schon gesichert ist
    karte: String,
    /// Der gesicherte Stand lädt noch
    laedt: bool,
    /// So viele Bildwechsel ist jedes Bild zu sehen.
    teiler: u32,
}

impl Quake {
    /// Startet Quake (einmal je Programmlauf): Spieldaten `pak` (dazu ein mit
    /// `fopen` lesbarer Pfad `pak_datei` für die Demos), Ordner für
    /// Konfiguration und Spielstände `ordner` (ohne „/“ am Ende).
    pub fn starten(pak: Pak, pak_datei: &str, ordner: &str) -> Self {
        Self::starten_mit(pak, pak_datei, ordner, std_starter)
    }

    /// Wie [`Quake::starten`], Thread über `starter` (mindestens [`STAPEL`]).
    pub fn starten_mit(pak: Pak, pak_datei: &str, ordner: &str, starter: Starter) -> Self {
        ffi::einrichten(pak, pak_datei);
        let wo = PathBuf::from(ordner);
        if !ffi::NUR_LESEN.load(Relaxed) {
            // (nach „Quit“ im Menü, oder der Strom fiel beim Austauschen aus)
            unterbrochenes_austauschen(&wo);
            stand_austauschen(&wo);
        }
        let laedt = !ffi::NUR_LESEN.load(Relaxed) && stand_ganz(&wo.join(AUTO)) && {
            // (auf der FAT-Partition ersetzt das Umbenennen nichts)
            let _ = std::fs::remove_file(wo.join(AUTO_LAEDT));
            std::fs::rename(wo.join(AUTO), wo.join(AUTO_LAEDT)).is_ok()
        };
        let ordner = ordner.to_string();
        let (auftrag_tx, auftrag_rx) = sync_channel::<f64>(1);
        let (fertig_tx, fertig_rx) = sync_channel::<()>(1);
        starter(Box::new(move || {
            let args: Vec<*mut c_char> = ["quake", "-basedir", &ordner, "-nocdaudio"]
                .iter()
                .map(|a| std::ffi::CString::new(*a).expect("Argument").into_raw())
                .chain([core::ptr::null_mut()])
                .collect();
            let argv = Box::leak(args.into_boxed_slice());
            ffi::stapel_merken();
            // SAFETY: argv bleibt für immer gültig; Quake läuft nur in diesem Thread.
            unsafe { ffi::QG_Create(4, argv.as_mut_ptr()) };
            // (leer: früher schrieb Quake sie an Ort und Stelle)
            if !std::fs::metadata(Path::new(&ordner).join(KONFIG)).is_ok_and(|m| m.len() > 0) {
                befehl(VORGABEN);
            }
            befehl(EINSTELLUNGEN);
            if laedt {
                befehl("load auto_laedt\n");
            }
            let _ = fertig_tx.send(());
            while let Ok(dt) = auftrag_rx.recv() {
                // SAFETY: wie oben.
                unsafe { ffi::QG_Tick(dt) };
                if fertig_tx.send(()).is_err() {
                    break;
                }
            }
        }));
        let _ = fertig_rx.recv();
        Self {
            st: Steuerung::new(),
            modus: Modus::Vorfuehrung,
            pal: ffi::gemeinsam().pal,
            auftrag: auftrag_tx,
            fertig: fertig_rx,
            autopilot: None,
            ordner: wo,
            karte: String::new(),
            laedt,
            teiler: 2,
        }
    }

    /// Messlauf (Board-Langlauf): Quake spielt sich selbst per simulierter
    /// Touch-Eingabe und wechselt alle 2 min Spielzeit das Level (siehe
    /// [`autopilot`]); „Screen size“ steht solange auf 120. Zeilen je
    /// Levelwechsel über [`beim_bericht`].
    pub fn autopilot(&mut self, an: bool) {
        match (an, self.autopilot.take()) {
            (true, laufend) => self.autopilot = Some(laufend.unwrap_or_else(Autopilot::starten)),
            (false, Some(a)) => a.beenden(),
            (false, None) => {}
        }
    }

    /// Simulation/Tests: Zeit läuft nur mit `update` weiter.
    pub fn virtuelle_zeit() {
        ffi::VIRTUELL.store(true, Relaxed);
    }

    pub fn modus(&self) -> Modus {
        self.modus
    }

    /// Gezeichnete Quake-Bilder seit dem Start.
    pub fn bilder(&self) -> u32 {
        ffi::gemeinsam().bilder
    }
}

impl Spiel for Quake {
    fn update(&mut self, input: &Input, dt: f32) -> Wechsel {
        let dt = dt.clamp(0.001, 0.1);
        if ffi::VIRTUELL.load(Relaxed) {
            ffi::ZEIT_US.fetch_add((dt * 1e6) as u32, Relaxed);
        }
        // SAFETY: reine Abfrage.
        self.modus = Modus::aus_c(unsafe { ffi::QG_Modus() });
        let bot;
        let input = match &mut self.autopilot {
            Some(a) => {
                bot = a.schritt(input, self.modus, dt);
                &bot
            }
            None => input,
        };
        // Er ist da: angehalten im Menü warten, bis der Spieler so weit ist
        if self.laedt && ffi::im_spiel() {
            self.laedt = false;
            let _ = std::fs::rename(self.ordner.join(AUTO_LAEDT), self.ordner.join(AUTO));
            self.karte = ffi::karte();
            if self.modus == Modus::Spiel {
                befehl("togglemenu\n");
            }
        }
        // Jedes neue Level gleich sichern: Tot oder auf der Auswertung geht es
        // nicht mehr, dann ginge es sonst beim vorletzten Mal weiter
        let sichert = !self.laedt && !ffi::NUR_LESEN.load(Relaxed) && self.modus == Modus::Spiel && ffi::im_spiel() && ffi::karte() != self.karte;
        if sichert {
            self.karte = ffi::karte();
            // (der vorige gilt schon: So liegen nie drei nebeneinander)
            stand_austauschen(&self.ordner);
            befehl("save auto_neu\n");
        }
        let a = self.st.update(input, self.modus, dt);
        {
            let mut g = ffi::gemeinsam();
            g.tasten.extend(a.tasten);
            g.maus.0 += a.maus.0;
            g.maus.1 += a.maus.1;
            g.achsen = a.achsen;
        }
        // Ein Schritt im Quake-Thread; währenddessen wartet die Bildschleife.
        if self.auftrag.send(dt as f64).is_ok() {
            let _ = self.fertig.recv();
        }
        let g = ffi::gemeinsam();
        self.pal = g.pal;
        if g.beendet { Wechsel::Starte(SpielId::Konsole) } else { Wechsel::Bleiben }
    }

    fn render_size(&self) -> (usize, usize) {
        if nativ::panel().is_some() { SZENE } else { (W, H) }
    }

    fn touch_raster(&self) -> (u16, u16) {
        (W as u16, H as u16)
    }

    /// Quake rechnet je Bild 20–36 ms auf einem Kern: fest jeder zweite
    /// Bildwechsel (33 bzw. 30 Bilder/s); hält eine Karte den nicht, jeder
    /// dritte – das wirkt gleichmässiger als ein schwankender Takt.
    fn stufen(&self, _panel: (usize, usize)) -> Vec<Stufe> {
        let s = |teiler| Stufe::neu(SZENE.0, SZENE.1, teiler);
        vec![s(2), s(3)]
    }

    fn stufe(&mut self, s: Stufe) {
        self.teiler = s.teiler;
    }

    fn bild(&mut self, fd: &mut FrameData, _perf: &Perf) {
        let st = &self.st;
        let mut anzeigen = |c: &mut Canvas| {
            ui::bild_kanten(c, ui::bild_im_raster(BILD, SZENE), hex(0x262028));
            st.zeichne(c);
        };
        // In Displaypunkten geht Quakes Bild in einem Schritt auf den Schirm
        // (PPA genau ×3 bzw. ×2) statt erst gemittelt auf 480×360.
        let ziel = if let Some((_, hoch)) = nativ::panel() {
            fd.flach(SZENE.0, SZENE.1, &|_| 0, &mut |_| {});
            fd.overlay_raster(W, H, &mut anzeigen);
            fd.balken(&|y| rand_farbe(y * H / hoch));
            (0, 0, SZENE.0 as i32, SZENE.1 as i32)
        } else {
            fd.flach(W, H, &rand_farbe, &mut anzeigen);
            BILD
        };
        let (bild, nummer) = {
            let g = ffi::gemeinsam();
            (g.bild, g.bilder)
        };
        if bild != 0 {
            // SAFETY: Quakes Bildpuffer (statisch), beschrieben nur in `QG_Tick` (gleicher Kern).
            let px = unsafe { core::slice::from_raw_parts(bild as *const u8, BREITE * HOEHE) };
            fd.palettenbild(px, BREITE, HOEHE, &self.pal, ziel, nummer as u64);
        }
    }

    fn ton(&mut self, _f: &mut dyn FnMut(AudioCmd)) {}

    fn speichern(&mut self) -> Option<Vec<u8>> {
        None
    }

    /// Z21: Einstellungen sichern (Wechsel zurück in die Konsole), dazu das
    /// Spiel zum Weiterspielen. (Tot, zwischen zwei Leveln und in der
    /// Vorführung sichert Quake nicht, dann bleibt der Anfang des Levels.)
    fn beenden(&mut self) {
        ffi::konfig_schreiben();
        if ffi::NUR_LESEN.load(Relaxed) {
            return;
        }
        if self.laedt {
            // (noch nicht geladen: Der Stand gilt weiter)
            let _ = std::fs::rename(self.ordner.join(AUTO_LAEDT), self.ordner.join(AUTO));
        } else if ffi::im_spiel() {
            stand_austauschen(&self.ordner);
            befehl("save auto_neu\n");
            if self.auftrag.send(0.1).is_ok() {
                let _ = self.fertig.recv();
            }
            stand_austauschen(&self.ordner);
        }
    }

    fn bildrate_teiler(&self) -> u32 {
        self.teiler
    }
}

fn rand_farbe(y: usize) -> u16 {
    let t = y as u32 * 12 / H as u32;
    let (r, g, b) = (12 + t, 9 + t / 2, 8 + t / 3);
    (((r & 0xF8) << 8) | ((g & 0xFC) << 3) | (b >> 3)) as u16
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nur_ein_ganzer_stand_wird_geladen() {
        let d = std::env::temp_dir().join(format!("quake_auto_{}.sav", std::process::id()));
        for (inhalt, ganz) in [("5\nE1M1\n{\n\"a\" \"1\"\n}\n", true), ("5\nE1M1\n{\n\"a\" \"1", false), ("", false)] {
            std::fs::write(&d, inhalt).unwrap();
            assert_eq!(stand_ganz(&d), ganz, "{inhalt:?}");
        }
        std::fs::remove_file(&d).unwrap();
        assert!(!stand_ganz(&d), "fehlt");
    }

    /// Fiel beim Austauschen der Strom aus, gilt eine ganze Nebendatei; eine
    /// halbe ist weg, und die alte Datei bleibt.
    #[test]
    fn unterbrochenes_speichern_wird_zu_ende_gebracht() {
        let ordner = std::env::temp_dir().join(format!("quake_austauschen_{}", std::process::id()));
        std::fs::create_dir_all(ordner.join("id1")).unwrap();
        let (stand, konfig) = ("5\nE1M1\n{\n\"a\" \"1\"\n}\n", "volume \"0.3\"\n");
        for (name, inhalt) in [
            ("s0.sav.neu", stand),
            ("s1.sav", "alt"),
            ("s1.sav.neu", stand),
            ("s2.sav", "alt"),
            ("s2.sav.neu", &stand[..9]),
            ("s11.sav.neu", ""),
            ("config.cfg.neu", konfig),
        ] {
            std::fs::write(ordner.join("id1").join(name), inhalt).unwrap();
        }
        unterbrochenes_austauschen(&ordner);
        let da = |name: &str| std::fs::read_to_string(ordner.join("id1").join(name)).ok();
        assert_eq!([da("s0.sav"), da("s1.sav"), da("s2.sav"), da("s11.sav"), da("config.cfg")], [Some(stand.into()), Some(stand.into()), Some("alt".into()), None, Some(konfig.into())]);
        assert_eq!(std::fs::read_dir(ordner.join("id1")).unwrap().count(), 4, "keine Nebendatei übrig");
        std::fs::remove_dir_all(&ordner).unwrap();
    }

    /// Ganzer Ablauf mit der echten PAK (falls vorhanden): Vorführung →
    /// Menü per Tipp → Bild kommt an. Ein Test: Quake gibt es nur einmal je Prozess.
    #[test]
    fn quake_startet_und_zeigt_bilder() {
        let pfad = Path::new(env!("CARGO_MANIFEST_DIR")).join("pak/pak0.pak");
        let Ok(pak) = std::fs::read(&pfad) else {
            eprintln!("pak0.pak fehlt – Test übersprungen");
            return;
        };
        let ordner = std::env::temp_dir().join("quake_konsole_test");
        let _ = std::fs::remove_dir_all(&ordner);
        std::fs::create_dir_all(ordner.join("id1")).unwrap();
        Quake::virtuelle_zeit();
        let mut q = Quake::starten(Pak::Speicher(Box::leak(pak.into_boxed_slice())), pfad.to_str().unwrap(), ordner.to_str().unwrap());
        let dt = 1.0 / 30.0;
        for _ in 0..90 {
            q.update(&Input::default(), dt);
        }
        assert!(q.bilder() > 30, "Quake zeichnet ({})", q.bilder());
        let mut fd = FrameData::new();
        q.bild(&mut fd, &Perf::default());
        // Antippen öffnet das Menü.
        q.update(&Input::touch_at(320, 180), dt);
        for _ in 0..10 {
            q.update(&Input::default(), dt);
        }
        assert_eq!(q.modus(), Modus::Menue);
        // Bilder für die Durchsicht (nur mit QUAKE_BILDER=Ordner; mit
        // SCHIRM=1280x720 wie auf dem Display).
        let Ok(ziel) = std::env::var("QUAKE_BILDER") else { return };
        if let Some((w, h)) = std::env::var("SCHIRM").ok().and_then(|s| {
            let (w, h) = s.split_once('x')?;
            Some((w.parse().ok()?, h.parse().ok()?))
        }) {
            nativ::einschalten(w, h);
        }
        let ziel = Path::new(&ziel);
        std::fs::create_dir_all(ziel).unwrap();
        let mut r = konsole::Rahmen::new(Box::new(q));
        let warte = |r: &mut konsole::Rahmen, n: usize, i: Input| {
            for _ in 0..n {
                r.update(&i, dt);
            }
        };
        let zwei = |a: (u16, u16), b: (u16, u16)| Input { held: 0, touch: [Some(a), Some(b)] };
        bild_png(&mut r, &ziel.join("2_menue.png"));
        for _ in 0..2 {
            warte(&mut r, 1, Input::touch_at(600, 304));
            warte(&mut r, 15, Input::default());
        }
        warte(&mut r, 90, Input::default());
        warte(&mut r, 1, zwei((150, 250), (420, 200)));
        for i in 0..30u16 {
            warte(&mut r, 1, zwei((150, 205), (420 + i * 2, 200)));
        }
        warte(&mut r, 1, Input::touch_at(150, 205));
        warte(&mut r, 8, zwei((150, 205), (600, 310)));
        bild_png(&mut r, &ziel.join("3_spiel.png"));
    }

    fn bild_png(r: &mut konsole::Rahmen, pfad: &Path) {
        use pudding_core::render::{Scratch, Target};
        let (w, h) = r.render_size();
        let mut fd = FrameData::new();
        r.bild(&mut fd, &Perf { fps: 30.0, ..Perf::default() });
        if let Some((pw, ph)) = nativ::panel() {
            let v = nativ::vorschau(&fd, (w, h), (pw, ph), false);
            let rgb: Vec<u32> = v.iter().map(|&c| pudding_core::gfx::to_rgb888(c)).collect();
            std::fs::write(pfad, spatz::image::encode_png(pw, ph, &rgb)).unwrap();
            return;
        }
        let (mut farbe, mut tiefe) = (vec![0u16; w * h], vec![0u16; w * h]);
        let mut s = Scratch::default();
        let mut rest = Target::new(&mut farbe, &mut tiefe, w, h);
        for y in (8..h).step_by(8).chain([h]) {
            let (mut band, tail) = rest.split(y);
            fd.render_band(&mut s, &mut band);
            rest = tail;
        }
        let rgb: Vec<u32> = farbe.iter().map(|&c| pudding_core::gfx::to_rgb888(c)).collect();
        std::fs::write(pfad, spatz::image::encode_png(w, h, &rgb)).unwrap();
    }
}
