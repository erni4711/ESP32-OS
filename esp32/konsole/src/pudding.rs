//! Pudding-Panik als Spiel der Konsole: dieselbe App wie bisher, die
//! Rückkehr in den Desktop steht im Hauptmenü („ZUM DESKTOP“), die FPS zeigt
//! der Rahmen wie in jedem Spiel.

use crate::{Spiel, SpielId, Stufe, Wechsel};
use alloc::vec::Vec;
use core::sync::atomic::Ordering::Relaxed;
use pudding_core::app::{App, FrameData, Perf};
use pudding_core::audio::AudioCmd;
use pudding_core::gfx::{W, logical_h, logical_w, set_logical_h};
use pudding_core::input::Input;
use pudding_core::nativ;
use pudding_core::save::SaveData;

/// Pudding-Panik mit Spielstand (Bytes aus dem NVS) für die Konsole.
pub fn neu(spielstand: Option<&[u8]>) -> App {
    let mut app = App::new(spielstand.and_then(SaveData::from_bytes));
    app.konsole = true;
    if spielstand.is_none() {
        // (danach gilt der eigene Regler)
        app.save.settings.brightness = crate::HELLIGKEIT.load(Relaxed);
    }
    // In den Punkten des Displays gibt es keine Balken: Das Raster der
    // Anzeigen (320 breit) ist so hoch wie das Display (800×480: 192).
    if let Some((w, h)) = nativ::panel() {
        set_logical_h(h * W / w);
    }
    app
}

/// So viel schneller als die Uhr läuft Pudding-Panik. Bis zum Umstieg auf 66 Hz
/// wartete die Schleife nicht auf jeden Bildwechsel: Sie kam auf 63,2
/// Durchgänge je Sekunde und rückte jedes Mal um 1/55 s vor. Dieses Tempo
/// bleibt (Entscheid vom 23.11.), jetzt aber auf jedem Display gleich und mit
/// gleich langen Schritten.
pub const TEMPO: f32 = 63.2 / 55.0;

impl Spiel for App {
    fn update(&mut self, input: &Input, dt: f32) -> Wechsel {
        App::update(self, *input, dt * TEMPO);
        if self.zur_konsole() { Wechsel::Starte(SpielId::Konsole) } else { Wechsel::Bleiben }
    }

    fn render_size(&self) -> (usize, usize) {
        App::render_size(self)
    }

    fn touch_raster(&self) -> (u16, u16) {
        (logical_w() as u16, logical_h() as u16)
    }

    /// 3D in voller Rate; wird es eng, zuerst kleiner (Menüs, HUD und Schrift
    /// bleiben in Displaypunkten), dann fest jeder zweite Bildwechsel. Bei
    /// 720×1280 Punkten bringt die kleinere Szene nichts (gemessen 18,5 statt
    /// 18,2 ms): Dort zählt das Vergrössern.
    fn stufen(&self, panel: (usize, usize)) -> Vec<Stufe> {
        let [voll, klein] = nativ::szenen(panel);
        let s = |(w, h), teiler| Stufe::neu(w, h, teiler);
        if nativ::gross(panel) {
            return alloc::vec![s(voll, 1), s(voll, 2)];
        }
        alloc::vec![s(voll, 1), s(klein, 1), s(voll, 2)]
    }

    fn stufe(&mut self, s: Stufe) {
        self.szene = Some(s.szene);
        self.teiler = s.teiler;
    }

    fn bildrate_teiler(&self) -> u32 {
        self.teiler
    }

    fn bild(&mut self, fd: &mut FrameData, perf: &Perf) {
        self.perf = *perf;
        let (w, h) = App::render_size(self);
        self.prepare_scene(w, h);
        self.build_triangles();
        self.swap_frame(fd);
    }

    fn ton(&mut self, f: &mut dyn FnMut(AudioCmd)) {
        self.drain_audio(f);
    }

    fn speichern(&mut self) -> Option<Vec<u8>> {
        self.take_save().map(|b| b.to_vec())
    }

    fn beenden(&mut self) {
        self.stand_sichern();
    }

    fn eigene_home_taste(&self) -> bool {
        true
    }

    fn helligkeit(&self) -> u8 {
        self.settings().brightness
    }

    fn glatt(&self) -> bool {
        self.settings().smooth
    }

    fn gedreht(&self) -> bool {
        self.settings().flip
    }

    fn akku(&mut self, prozent: Option<u8>) {
        self.battery = prozent;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Rahmen;
    use alloc::boxed::Box;
    use pudding_core::input::btn;

    fn druecke(r: &mut Rahmen, b: u8) -> Wechsel {
        let w = r.update(&Input::buttons(b), 1.0 / 55.0);
        let w2 = r.update(&Input::default(), 1.0 / 55.0);
        if w == Wechsel::Bleiben { w2 } else { w }
    }

    /// Hauptmenü → ganz unten „ZUM DESKTOP“ → das Spiel will zur Konsole.
    #[test]
    fn hauptmenue_fuehrt_zur_konsole() {
        let mut r = Rahmen::new(Box::new(neu(None)));
        assert_eq!(druecke(&mut r, btn::JUMP), Wechsel::Bleiben); // Titel → Hauptmenü
        // Ohne Spielstand: NEUES SPIEL, OPTIONEN, REKORDE, ZUM DESKTOP.
        for _ in 0..3 {
            assert_eq!(druecke(&mut r, btn::DOWN), Wechsel::Bleiben);
        }
        assert_eq!(druecke(&mut r, btn::JUMP), Wechsel::Starte(SpielId::Konsole));
        assert!(r.speichern().is_some(), "Spielstand vor dem Wechsel");
    }

    /// Klingelt ein Wecker, beendet die Firmware das Spiel von aussen: Der
    /// Stand ist gesichert, auch ohne neuen Checkpoint. Im Menü ist das Spiel
    /// nur Kulisse und lässt ihn, wie er ist.
    #[test]
    fn beenden_sichert_das_laufende_kapitel() {
        let geladen = |r: &mut Rahmen| SaveData::from_bytes(&r.speichern().expect("gesichert")).unwrap();
        let mut app = neu(None);
        app.start_chapter(0, pudding_core::campaign::Difficulty::Easy);
        let mut r = Rahmen::new(Box::new(app));
        r.speichern();
        for _ in 0..5 * 55 {
            r.update(&Input::default(), 1.0 / 55.0);
        }
        assert!(r.speichern().is_none(), "seit dem Anfang nichts Neues");
        r.beenden();
        let p = geladen(&mut r).progress.expect("Kapitel");
        assert!(p.level == 0 && p.time_ms > 4000, "{p:?}");

        let stand = SaveData { progress: Some(pudding_core::save::Progress { level: 3, time_ms: 9000, ..Default::default() }), ..SaveData::default() };
        let mut r = Rahmen::new(Box::new(neu(Some(&stand.to_bytes()))));
        druecke(&mut r, btn::JUMP); // Titel → Hauptmenü
        r.beenden();
        assert_eq!(geladen(&mut r).progress, stand.progress, "im Menü unverändert");
    }

    /// Beim ersten Mal so hell wie das Gerät, wie jedes andere Spiel.
    #[test]
    fn erste_helligkeit_ist_die_des_geraets() {
        crate::HELLIGKEIT.store(2, Relaxed);
        assert_eq!(Spiel::helligkeit(&neu(None)), 2);
        crate::HELLIGKEIT.store(8, Relaxed);
    }

    /// Spielstand aus dem NVS kommt an (Einstellungen bleiben erhalten).
    #[test]
    fn spielstand_wird_geladen() {
        let mut save = SaveData::default();
        save.settings.show_fps = false;
        save.settings.brightness = 3;
        let app = neu(Some(&save.to_bytes()));
        assert!(!app.settings().show_fps);
        assert_eq!(Spiel::helligkeit(&app), 3);
        assert_eq!(Spiel::touch_raster(&app), (320, 180));
    }

    /// Ein Bild über den Rahmen: Dreiecke sind vorbereitet, Pudding zeichnet
    /// sein HUD selbst (keine Home-Taste vom Rahmen).
    #[test]
    fn bild_kommt_in_den_bilddaten_an() {
        let mut r = Rahmen::new(Box::new(neu(None)));
        r.update(&Input::default(), 1.0 / 55.0);
        let mut fd = FrameData::new();
        r.bild(&mut fd, &Perf { fps: 55.0, ..Perf::default() });
        assert!(fd.prims() > 0, "3D-Szene vorbereitet");
    }

    /// Gleiches Tempo auf jedem Display und jeder Stufe: Nach zehn Sekunden
    /// steht die Spieluhr überall gleich, so weit wie früher bei 63,2
    /// Schritten zu 1/55 s.
    #[test]
    fn tempo_haengt_nicht_am_display() {
        let uhr = |dt: f32| {
            let mut app = neu(None);
            app.start_chapter(0, pudding_core::campaign::Difficulty::Easy);
            for _ in 0..(10.0 / dt).round() as usize {
                Spiel::update(&mut app, &Input::default(), dt);
            }
            app.spielzeit()
        };
        let frueher = 10.0 * TEMPO;
        for hz in [66.06, 60.46, 33.03, 30.23] {
            let t = uhr(1.0 / hz);
            assert!((t - frueher).abs() < 0.12, "{hz} Hz: {t} statt {frueher}");
        }
    }

    #[test]
    fn stufen_fuer_beide_boards() {
        for (panel, voll, zweite) in [((1280, 720), (640, 360), 2), ((800, 480), (640, 384), 1)] {
            let mut app = neu(None);
            let stufen = app.stufen(panel);
            assert_eq!((stufen[0].szene, stufen[0].teiler), (voll, 1));
            app.stufe(stufen[1]);
            assert_eq!(Spiel::render_size(&app), stufen[1].szene);
            assert_eq!(app.bildrate_teiler(), zweite);
        }
    }
}
