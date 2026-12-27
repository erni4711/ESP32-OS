//! Spielekonsole: gemeinsamer Rahmen für alle Spiele auf dem Board.

#![no_std]

extern crate alloc;
#[cfg(test)]
extern crate std;

pub mod kunst;
pub mod launcher;
pub mod messlauf;
pub mod pudding;
pub mod spieldaten;
pub mod start;
pub mod ui;

use alloc::boxed::Box;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU8, Ordering::Relaxed};
use pudding_core::app::{FrameData, Perf};
use pudding_core::audio::AudioCmd;
use pudding_core::input::{Input, MAX_TOUCH};
pub use pudding_core::taktwahl::{Stufe, Taktwahl};

/// Helligkeit des Geräts (1..=10): gilt in jedem Spiel ohne eigenen Regler.
pub static HELLIGKEIT: AtomicU8 = AtomicU8::new(8);

/// Was nach einem Spielschritt passieren soll.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wechsel {
    Bleiben,
    /// Dieses Spiel (bzw. das Konsolen-Menü) starten – auf dem Board per Neustart.
    Starte(SpielId),
}

/// Ein Spiel der Konsole. Die Firmware ruft je Bild `update` (fester oder
/// gemessener Zeitschritt) und `bild` (Bild in `fd` vorbereiten; `fd` muss
/// danach unabhängig vom Spielzustand sein – es wird gezeichnet, während
/// das Spiel weiterläuft).
pub trait Spiel {
    fn update(&mut self, input: &Input, dt: f32) -> Wechsel;
    /// Renderauflösung (quer), z. B. 640×360.
    fn render_size(&self) -> (usize, usize);
    /// Raster der Touch-Koordinaten in `Input` (Standard: Renderauflösung).
    fn touch_raster(&self) -> (u16, u16) {
        let (w, h) = self.render_size();
        (w as u16, h as u16)
    }
    fn bild(&mut self, fd: &mut FrameData, perf: &Perf);
    /// Tonbefehle dieses Bildes abholen.
    fn ton(&mut self, f: &mut dyn FnMut(AudioCmd));
    /// Spielstand, falls er gespeichert werden soll.
    fn speichern(&mut self) -> Option<Vec<u8>>;
    /// Das Spiel bringt eine eigene Rückkehr zur Konsole mit (Menüeintrag)
    /// bzw. ist selbst die Konsole – dann keine Home-Taste vom Rahmen.
    fn eigene_home_taste(&self) -> bool {
        false
    }
    /// Das Spiel zeichnet seine FPS-Anzeige selbst.
    fn eigene_fps(&self) -> bool {
        false
    }
    /// Display-Helligkeit 1..=10.
    fn helligkeit(&self) -> u8 {
        HELLIGKEIT.load(Relaxed)
    }
    /// Vergrössern weich (bilinear, PPA) statt scharf.
    fn glatt(&self) -> bool {
        true
    }
    /// Bild (und Touch) um 180° gedreht.
    fn gedreht(&self) -> bool {
        false
    }
    /// Akkustand in Prozent, falls die Firmware ihn kennt (alle ~2 s).
    fn akku(&mut self, _prozent: Option<u8>) {}
    /// Sekunden ohne Eingabe, bis das Hintergrundlicht ausgeht (None = nie).
    fn bildschirm_aus_s(&self) -> Option<u32> {
        Some(300)
    }
    /// Sekunden nach dem Abschalten des Lichts bis zum Ruhezustand
    /// (Panel schläft, Schleife gedrosselt; None = nie).
    fn ruhe_nach_s(&self) -> Option<u32> {
        Some(300)
    }
    /// Ruhezustand sofort (z. B. Menüeintrag); einmal true je Wunsch.
    fn ruhe_jetzt(&mut self) -> bool {
        false
    }
    /// Bildschirm an lassen bzw. aufwecken, ohne die Eingabe zu sperren
    /// (z. B. Wecker klingelt); zählt wie eine Eingabe für Schoner/Ruhe.
    fn wach_halten(&mut self) -> bool {
        false
    }
    /// Eigene Eingabequelle des Spiels (Touch-Autopilot): einen Schritt
    /// vorrücken; true = ein Finger liegt. Die Firmware ruft das in jedem
    /// Durchlauf (auch im Ruhezustand) und zählt es für Schoner/Aufwecken.
    fn fremde_eingabe(&mut self) -> bool {
        false
    }
    /// Die laufende Berührung dient nur dem Aufwecken (nicht weitergeben).
    fn eingabe_sperren(&mut self, _an: bool) {}
    /// Sekunden ohne Eingabe (jedes Bild; Z67: Sperre nach Zeit).
    fn leerlauf(&mut self, _sekunden: u32) {}
    /// Bildschirmschoner an (Licht aus bzw. gedimmt) oder wieder aus (Z51:
    /// Sperrbildschirm).
    fn schoner(&mut self, _an: bool) {}
    /// Helligkeit während des Schoners (0 = Licht aus; Z51 Always-on: 1).
    fn schoner_helligkeit(&self) -> u8 {
        0
    }
    /// Vor dem Neustart in ein anderes Spiel (Einstellungen sichern o. ä.).
    fn beenden(&mut self) {}
    /// Jedes Bild so viele Bildwechsel des Displays lang zeigen (1 = volle
    /// Bildrate). Ein Spiel, das die volle Rate nicht schafft, wirkt mit
    /// festem Takt (2 = halbe Rate) gleichmässiger als mit schwankendem.
    fn bildrate_teiler(&self) -> u32 {
        1
    }
    /// Stufen, zwischen denen die [`Taktwahl`] nach der gemessenen Bildzeit
    /// wählt (beste zuerst), für ein `panel` grosses Display (quer); leer:
    /// Auflösung und Takt stehen fest.
    fn stufen(&self, _panel: (usize, usize)) -> Vec<Stufe> {
        Vec::new()
    }
    /// Ab dem nächsten Bild gilt diese Stufe ([`Spiel::render_size`] und
    /// [`Spiel::bildrate_teiler`] liefern dann ihre Werte).
    fn stufe(&mut self, _s: Stufe) {}
    /// Das zuletzt vorbereitete Bild ist gleich dem angezeigten (ESP32-OS-
    /// Desktop ohne Änderung): die Firmware zeichnet dann nichts neu.
    fn unveraendert(&self) -> bool {
        false
    }
    /// Wo sich das zuletzt vorbereitete Bild gegenüber dem vorigen geändert
    /// hat; None = alles (Standard). Die Firmware gibt dann nur das neu aus
    /// (O1: Scrollen im Browser; Z95: auch nur die Spalten).
    fn geaendert(&self) -> Option<pudding_core::present::Geaendert> {
        None
    }
}

/// Rahmen um jedes Spiel: Home-Taste (Finger auf der Taste erreicht das
/// Spiel nie) und FPS-Anzeige über jedem Bild.
pub struct Rahmen {
    spiel: Box<dyn Spiel>,
    home: ui::HomeTaste,
    nur_lesen: bool,
    /// Bildwechsel des Displays je Sekunde (rechnerisch, dann gemessen).
    hz: f32,
    takt: Option<Taktwahl>,
    #[cfg(test)]
    weitergegeben: usize,
}

impl Rahmen {
    pub fn new(spiel: Box<dyn Spiel>) -> Self {
        Self {
            spiel,
            home: ui::HomeTaste::default(),
            nur_lesen: false,
            hz: 60.0,
            takt: None,
            #[cfg(test)]
            weitergegeben: 0,
        }
    }

    /// Messlauf: Das Spiel läuft, gespeichert wird nichts – weder Spielstand
    /// noch Welt noch Einstellungen ([`Rahmen::speichern`] liefert nichts,
    /// [`Rahmen::beenden`] erreicht das Spiel nicht). Doom und Quake öffnen
    /// ihre Dateien selbst und haben dafür eine eigene Sperre
    /// (`doom::nur_lesen`, `quake::nur_lesen`).
    pub fn messlauf(&mut self) {
        self.nur_lesen = true;
    }

    /// Vor dem ersten Bild: Grösse des Displays (quer) und seine Bildwechsel
    /// je Sekunde. Das Spiel beginnt auf seiner besten Stufe.
    pub fn display(&mut self, panel: (usize, usize), hz: f32) {
        self.hz = hz;
        let stufen = self.spiel.stufen(panel);
        self.takt = (!stufen.is_empty()).then(|| Taktwahl::neu(stufen));
        self.stufe_uebernehmen();
    }

    /// Messung am Board: Stufe `n` (0 = beste) festhalten.
    pub fn stufe_festhalten(&mut self, n: usize) {
        if let Some(t) = &mut self.takt {
            t.festhalten(n);
        }
        self.stufe_uebernehmen();
    }

    /// Nach jedem Bild, siehe [`Taktwahl::bild`] (Millisekunden). Liefert die
    /// neue Stufe, wenn sie gewechselt hat.
    pub fn gemessen(&mut self, arbeit: f32, szene: f32, periode: f32) -> Option<(usize, Stufe)> {
        self.hz = 1000.0 / periode.max(1.0);
        let t = self.takt.as_mut()?;
        if !t.bild(arbeit, szene, periode) {
            return None;
        }
        let neu = (t.nummer(), t.stufe());
        self.stufe_uebernehmen();
        Some(neu)
    }

    fn stufe_uebernehmen(&mut self) {
        if let Some(t) = &self.takt {
            self.spiel.stufe(t.stufe());
        }
    }

    pub fn update(&mut self, input: &Input, dt: f32) -> Wechsel {
        if self.spiel.eigene_home_taste() {
            return self.weiter(*input, dt);
        }
        let h = self.home.update(input);
        let fuer_spiel = if h.verbraucht { Input { touch: [None; MAX_TOUCH], ..*input } } else { *input };
        let w = self.weiter(fuer_spiel, dt);
        if h.ausgeloest { Wechsel::Starte(SpielId::Konsole) } else { w }
    }

    fn weiter(&mut self, input: Input, dt: f32) -> Wechsel {
        #[cfg(test)]
        {
            self.weitergegeben += input.touching() as usize;
        }
        self.spiel.update(&input, dt)
    }

    #[cfg(test)]
    fn beruehrungen_im_spiel(&self) -> usize {
        self.weitergegeben
    }

    pub fn bild(&mut self, fd: &mut FrameData, perf: &Perf) {
        self.spiel.bild(fd, perf);
        let home = !self.spiel.eigene_home_taste();
        let fps = !self.spiel.eigene_fps();
        if home || fps {
            let gedrueckt = self.home.gedrueckt();
            let einheit = fd.overlay_massstab() as i32;
            let teiler = self.spiel.bildrate_teiler().max(1);
            let hz = self.hz;
            fd.dazu(&mut |c| {
                if home {
                    ui::home_taste(c, gedrueckt);
                }
                if fps {
                    ui::fps_einheit(c, perf.fps, hz / teiler as f32, if home { ui::FPS_X } else { 8 }, einheit);
                }
            });
        }
        fd.abschliessen();
    }

    pub fn render_size(&self) -> (usize, usize) {
        self.spiel.render_size()
    }

    pub fn touch_raster(&self) -> (u16, u16) {
        self.spiel.touch_raster()
    }

    pub fn ton(&mut self, f: &mut dyn FnMut(AudioCmd)) {
        self.spiel.ton(f);
    }

    pub fn speichern(&mut self) -> Option<Vec<u8>> {
        // (abholen: sonst meldet das Spiel denselben Stand immer wieder)
        self.spiel.speichern().filter(|_| !self.nur_lesen)
    }

    pub fn helligkeit(&self) -> u8 {
        self.spiel.helligkeit()
    }

    pub fn glatt(&self) -> bool {
        self.spiel.glatt()
    }

    pub fn gedreht(&self) -> bool {
        self.spiel.gedreht()
    }

    pub fn akku(&mut self, prozent: Option<u8>) {
        self.spiel.akku(prozent);
    }

    pub fn bildschirm_aus_s(&self) -> Option<u32> {
        self.spiel.bildschirm_aus_s()
    }

    pub fn ruhe_nach_s(&self) -> Option<u32> {
        self.spiel.ruhe_nach_s()
    }

    pub fn ruhe_jetzt(&mut self) -> bool {
        self.spiel.ruhe_jetzt()
    }

    pub fn wach_halten(&mut self) -> bool {
        self.spiel.wach_halten()
    }

    pub fn fremde_eingabe(&mut self) -> bool {
        self.spiel.fremde_eingabe()
    }

    pub fn eingabe_sperren(&mut self, an: bool) {
        self.spiel.eingabe_sperren(an);
    }

    /// Z67: Sekunden ohne Eingabe an das Spiel bzw. den Desktop.
    pub fn leerlauf(&mut self, sekunden: u32) {
        self.spiel.leerlauf(sekunden);
    }

    /// Z51: Schoner an/aus an das Spiel bzw. den Desktop melden.
    pub fn schoner(&mut self, an: bool) {
        self.spiel.schoner(an);
    }

    pub fn schoner_helligkeit(&self) -> u8 {
        self.spiel.schoner_helligkeit()
    }

    pub fn beenden(&mut self) {
        if !self.nur_lesen {
            self.spiel.beenden();
        }
    }

    pub fn bildrate_teiler(&self) -> u32 {
        self.spiel.bildrate_teiler().max(1)
    }

    /// Siehe [`Spiel::unveraendert`].
    pub fn unveraendert(&self) -> bool {
        self.spiel.unveraendert()
    }

    /// Siehe [`Spiel::geaendert`]; zeichnet der Rahmen selbst etwas
    /// darüber (Home-Taste, FPS), ändert sich das Bild auch dort → alles.
    pub fn geaendert(&self) -> Option<pudding_core::present::Geaendert> {
        if !self.spiel.eigene_home_taste() || !self.spiel.eigene_fps() {
            return None;
        }
        self.spiel.geaendert()
    }
}

/// Die Spiele der Konsole. Die Zahl (`als_u8`) steht im NVS als Startziel –
/// Reihenfolge nicht ändern, nur hinten anfügen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpielId {
    Konsole,
    Pudding,
    Doom,
    Wuerfelwelt,
    Quake,
}

impl SpielId {
    pub const ALLE: [SpielId; 5] = [SpielId::Konsole, SpielId::Pudding, SpielId::Doom, SpielId::Wuerfelwelt, SpielId::Quake];
    /// Die Spiele im Menü (ohne die Konsole selbst).
    pub const SPIELE: [SpielId; 4] = [SpielId::Pudding, SpielId::Doom, SpielId::Quake, SpielId::Wuerfelwelt];

    pub fn als_u8(self) -> u8 {
        self as u8
    }

    pub fn aus_u8(v: u8) -> Option<Self> {
        Self::ALLE.get(v as usize).copied()
    }

    /// Kurzer Name ohne Sonderzeichen (Messung, Bauoptionen).
    pub fn name(self) -> &'static str {
        match self {
            SpielId::Konsole => "konsole",
            SpielId::Pudding => "pudding",
            SpielId::Doom => "doom",
            SpielId::Wuerfelwelt => "wuerfelwelt",
            SpielId::Quake => "quake",
        }
    }

    /// Schlüssel des Spielstands im NVS (Namensraum „pudding“); Pudding-Panik
    /// behält seinen bisherigen Schlüssel.
    pub fn nvs_schluessel(self) -> &'static str {
        match self {
            SpielId::Konsole => "konsole",
            SpielId::Pudding => "save",
            SpielId::Doom => "doom",
            SpielId::Wuerfelwelt => "wuerfelwelt",
            SpielId::Quake => "quake",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::collections::BTreeSet;
    use alloc::vec;
    use pudding_core::app::FrameData;
    use pudding_core::render::{Scratch, Target};
    use pudding_core::app::Perf;
    use pudding_core::audio::AudioCmd;
    use pudding_core::input::Input;

    #[test]
    fn schluessel_sind_eindeutig() {
        let mut gesehen = BTreeSet::new();
        for id in SpielId::ALLE {
            let k = id.nvs_schluessel();
            assert!(!k.is_empty() && k.len() <= 15, "NVS-Schlüssel {k:?}");
            assert!(gesehen.insert(k), "doppelt: {k}");
        }
    }

    #[test]
    fn ids_hin_und_zurueck() {
        for id in SpielId::ALLE {
            assert_eq!(SpielId::aus_u8(id.als_u8()), Some(id));
        }
        assert_eq!(SpielId::aus_u8(200), None);
    }

    fn zeichnen(fd: &FrameData, w: usize, h: usize) -> alloc::vec::Vec<u16> {
        let (mut farbe, mut tiefe) = (vec![0u16; w * h], vec![0u16; w * h]);
        let mut s = Scratch::default();
        let mut rest = Target::new(&mut farbe, &mut tiefe, w, h);
        for y in (8..h).step_by(8).chain([h]) {
            let (mut band, tail) = rest.split(y);
            fd.render_band(&mut s, &mut band);
            rest = tail;
        }
        farbe
    }

    /// Spiel-Attrappe: merkt sich die Berührungen, zeichnet Grau.
    #[derive(Default)]
    struct Attrappe {
        beruehrungen: usize,
        eigene_home: bool,
        /// Will bei jeder Gelegenheit speichern; zählt `beenden`.
        beendet: alloc::rc::Rc<core::cell::Cell<u32>>,
        speichert: bool,
        leiter: alloc::vec::Vec<Stufe>,
        jetzt: Option<Stufe>,
    }

    impl Spiel for Attrappe {
        fn stufen(&self, _panel: (usize, usize)) -> alloc::vec::Vec<Stufe> {
            self.leiter.clone()
        }
        fn stufe(&mut self, s: Stufe) {
            self.jetzt = Some(s);
        }
        fn bildrate_teiler(&self) -> u32 {
            self.jetzt.map_or(1, |s| s.teiler)
        }
        fn update(&mut self, input: &Input, _dt: f32) -> Wechsel {
            self.beruehrungen += input.touching() as usize;
            Wechsel::Bleiben
        }
        fn render_size(&self) -> (usize, usize) {
            (640, 360)
        }
        fn bild(&mut self, fd: &mut FrameData, _perf: &Perf) {
            fd.flach(640, 360, &|_| 0x4208, &mut |_| {});
        }
        fn ton(&mut self, _f: &mut dyn FnMut(AudioCmd)) {}
        fn speichern(&mut self) -> Option<alloc::vec::Vec<u8>> {
            self.speichert.then(|| vec![1, 2, 3])
        }
        fn beenden(&mut self) {
            self.beendet.set(self.beendet.get() + 1);
        }
        fn eigene_home_taste(&self) -> bool {
            self.eigene_home
        }
    }

    /// Der Rahmen gibt dem Spiel die erste Stufe, wechselt nach der Messung
    /// und nimmt ohne Leiter die Werte des Spiels.
    #[test]
    fn stufe_folgt_der_messung() {
        let leiter = vec![Stufe::neu(640, 360, 1), Stufe::neu(640, 360, 2)];
        let mut r = Rahmen::new(alloc::boxed::Box::new(Attrappe { leiter: leiter.clone(), ..Default::default() }));
        r.display((1280, 720), 66.06);
        assert_eq!(r.bildrate_teiler(), 1);
        for _ in 0..600 {
            assert_eq!(r.gemessen(11.0, 6.0, 15.14), None, "passt: kein Wechsel");
        }
        let neu = (0..40).find_map(|_| r.gemessen(19.0, 8.0, 15.14));
        assert_eq!(neu, Some((1, leiter[1])));
        assert_eq!(r.bildrate_teiler(), 2);
        r.stufe_festhalten(0);
        assert!((0..400).all(|_| r.gemessen(19.0, 8.0, 15.14).is_none()), "festgehalten");
        assert_eq!(r.bildrate_teiler(), 1);
        let mut ohne = Rahmen::new(alloc::boxed::Box::new(Attrappe::default()));
        ohne.display((800, 480), 60.46);
        assert!((0..400).all(|_| ohne.gemessen(40.0, 8.0, 16.54).is_none()));
    }

    #[test]
    fn messlauf_speichert_nichts() {
        let beendet = alloc::rc::Rc::new(core::cell::Cell::new(0));
        let mut r = Rahmen::new(alloc::boxed::Box::new(Attrappe { speichert: true, beendet: beendet.clone(), ..Default::default() }));
        assert!(r.speichern().is_some());
        r.beenden();
        assert_eq!(beendet.get(), 1);
        r.messlauf();
        for _ in 0..3 {
            r.update(&Input::default(), 0.02);
            assert_eq!(r.speichern(), None);
        }
        r.beenden();
        assert_eq!(beendet.get(), 1, "erreicht das Spiel nicht (Doom schriebe sonst default.cfg)");
    }

    /// Pudding-Panik im Messlauf bis nach dem Kapitelende und zurück in den
    /// Desktop: Rekord, Fortschritt und Einstellungen bleiben, wie sie waren.
    #[test]
    fn messlauf_mit_pudding_speichert_nichts() {
        let mut app = crate::pudding::neu(None);
        app.start_chapter(0, pudding_core::campaign::Difficulty::Easy);
        app.set_autopilot(true);
        let mut r = Rahmen::new(alloc::boxed::Box::new(app));
        r.messlauf();
        for _ in 0..60 * 180 {
            r.update(&Input::default(), 1.0 / 60.0);
            assert_eq!(r.speichern(), None);
        }
        r.beenden();
        assert_eq!(r.speichern(), None);
    }

    #[test]
    fn dazu_zeichnet_ueber_das_flache_bild() {
        let mut fd = FrameData::new();
        fd.flach(640, 360, &|_| 1, &mut |_| {});
        fd.dazu(&mut |c| c.fill_rect(300, 100, 10, 10, 0x07E0));
        let farbe = zeichnen(&fd, 640, 360);
        assert_eq!(farbe[105 * 640 + 305], 0x07E0);
        assert_eq!(farbe[200 * 640 + 305], 1);
    }

    #[test]
    fn home_tipp_geht_nicht_ins_spiel_und_fuehrt_zur_konsole() {
        let mut r = Rahmen::new(alloc::boxed::Box::new(Attrappe::default()));
        assert_eq!(r.update(&Input::touch_at(30, 30), 0.02), Wechsel::Bleiben);
        assert_eq!(r.update(&Input::default(), 0.02), Wechsel::Starte(SpielId::Konsole));
        let mut r = Rahmen::new(alloc::boxed::Box::new(Attrappe::default()));
        r.update(&Input::touch_at(30, 30), 0.02);
        r.update(&Input::touch_at(400, 200), 0.02);
        assert_eq!(r.beruehrungen_im_spiel(), 0, "Home-Finger erreicht das Spiel nie");
    }

    #[test]
    fn tipp_ins_spiel_kommt_an() {
        let mut r = Rahmen::new(alloc::boxed::Box::new(Attrappe::default()));
        r.update(&Input::touch_at(400, 200), 0.02);
        assert_eq!(r.beruehrungen_im_spiel(), 1);
    }

    #[test]
    fn spiel_mit_eigener_home_taste_bekommt_alles() {
        let mut r = Rahmen::new(alloc::boxed::Box::new(Attrappe { eigene_home: true, ..Default::default() }));
        assert_eq!(r.update(&Input::touch_at(30, 30), 0.02), Wechsel::Bleiben);
        assert_eq!(r.update(&Input::default(), 0.02), Wechsel::Bleiben);
        assert_eq!(r.beruehrungen_im_spiel(), 1);
    }

    #[test]
    fn rahmen_zeichnet_fps_und_home_dazu() {
        let mut r = Rahmen::new(alloc::boxed::Box::new(Attrappe::default()));
        let mut fd = FrameData::new();
        r.bild(&mut fd, &Perf { fps: 55.0, ..Perf::default() });
        let farbe = zeichnen(&fd, 640, 360);
        let anders = |x0: usize, x1: usize, y0: usize, y1: usize| {
            (y0..y1).any(|y| (x0..x1).any(|x| farbe[y * 640 + x] != 0x4208))
        };
        assert!(anders(8, 52, 8, 52), "Home-Taste");
        assert!(anders(60, 160, 14, 38), "FPS");
        assert!(!anders(200, 600, 100, 300), "Spielfläche unberührt");
    }

    #[test]
    fn flaches_bild_zeichnet_himmel_und_overlay() {
        let (w, h) = (640, 360);
        let mut fd = FrameData::new();
        fd.flach(w, h, &|y| y as u16, &mut |c| c.fill_rect(100, 50, 20, 10, 0xF800));
        let (mut farbe, mut tiefe) = (vec![0u16; w * h], vec![0u16; w * h]);
        let mut s = Scratch::default();
        let mut rest = Target::new(&mut farbe, &mut tiefe, w, h);
        for y in (8..h).step_by(8).chain([h]) {
            let (mut band, tail) = rest.split(y);
            fd.render_band(&mut s, &mut band);
            rest = tail;
        }
        assert_eq!(farbe[10 * w + 5], 10, "Himmel der Zeile 10");
        assert_eq!(farbe[55 * w + 110], 0xF800, "im Rechteck");
        assert_eq!(farbe[200 * w + 300], 200, "Himmel der Zeile 200");
    }
}
