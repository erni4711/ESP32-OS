//! Würfelwelt: eine Insel aus Blöcken zum Erkunden und Bauen – komplett in
//! Rust auf dem eigenen 3D-Renderer der Konsole. Tag und Nacht, Wasser,
//! Wälder, Berge mit Schnee; Blöcke abbauen und setzen, fliegen.

#![no_std]

extern crate alloc;
#[cfg(test)]
extern crate std;

pub mod himmel;
pub mod netz;
pub mod spieler;
pub mod steuerung;
pub mod welt;

use alloc::vec::Vec;
use konsole::{Spiel, Stufe, Wechsel};
use pudding_core::app::{FrameData, Perf};
use pudding_core::audio::{AudioCmd, Sfx};
use pudding_core::gfx::{Canvas, hex};
use pudding_core::input::Input;
use pudding_core::nativ;
use spatz::color::Color;
use spatz::math::{Mat4, Vec3, cos, floor, sin};
use spatz::render::{Camera, DrawList, DrawMode, DrawParams, Mesh, MeshId, MeshStore};
use spieler::{Absicht, Spieler};
use steuerung::{SLOTS, Steuerung, slot_rechteck_mit};
use welt::{ABSCHNITT, Block, GX, GZ, NX, NY, NZ, Seite, Treffer, WASSER, Welt, abschnitt_index};

pub const W: usize = 640;
pub const H: usize = 360;
const REICHWEITE: f32 = 6.0;

/// Blöcke der Leiste.
pub const LEISTE: [Block; SLOTS] = [
    Block::Erde,
    Block::Stein,
    Block::Bretter,
    Block::Ziegel,
    Block::Glas,
    Block::Sand,
    Block::Stamm,
    Block::Laub,
    Block::Lampe,
];

struct Partikel {
    pos: Vec3,
    vel: Vec3,
    leben: f32,
    farbe: Color,
}

pub struct Wuerfelwelt {
    groesse: (usize, usize),
    welt: Welt,
    store: MeshStore,
    /// Je Abschnitt: 6 Richtungsnetze, durchscheinend, leuchtend.
    netze: Vec<[MeshId; 8]>,
    meer: MeshId,
    meer_boden: MeshId,
    list: DrawList,
    spieler: Spieler,
    st: Steuerung,
    zeit: f32,
    auswahl: usize,
    ziel: Option<Treffer>,
    abbau: f32,
    abbau_pos: [i32; 3],
    partikel: Vec<Partikel>,
    ton: Vec<AudioCmd>,
    geaendert: bool,
    speicher_t: f32,
    muss_speichern: bool,
    name_t: f32,
    schritt_weg: f32,
    bauer: netz::Bauer,
    /// Abschnitt des zuletzt geänderten Blocks (wird zuerst neu gebaut).
    zuletzt: Option<(i32, i32, i32)>,
    /// Entwicklung/Messung: dreht sich langsam, setzt und baut fortlaufend ab.
    pub autopilot: bool,
    autopilot_t: f32,
    /// Szene, Takt und Sichtweite (siehe [`Spiel::stufen`]).
    stufe: Stufe,
    /// Sichtweite jetzt (Anteil von [`himmel::NEBEL_ENDE`]); folgt der Stufe
    /// langsam, damit der Nebel nicht springt.
    sicht: f32,
}

fn hex_farbe(c: u32) -> Color {
    Color::hex(c)
}

/// Startpunkt: freie Wiese etwas oberhalb des Meeres, ~30 Felder von der
/// Inselmitte, Blick zur Mitte (Hügel, Berge, Wald im Bild).
fn startpunkt(w: &Welt) -> (Vec3, f32) {
    let (mx, mz) = (GX / 2, GZ / 2);
    for r in [30, 26, 34, 22, 38, 18, 14, 10] {
        for k in 0..24 {
            let a = k as f32 / 24.0 * core::f32::consts::TAU;
            let (x, z) = (mx + (cos(a) * r as f32) as i32, mz + (sin(a) * r as f32) as i32);
            let y = w.oberflaeche(x, z);
            if w.block(x, y, z) != Block::Gras || !(WASSER + 3..WASSER + 14).contains(&y) {
                continue;
            }
            let frei = (-3..=3).all(|dz| (-3..=3).all(|dx| (1..6).all(|dy| !w.block(x + dx, y + dy, z + dz).fest())));
            if frei {
                let (dx, dz) = ((mx - x) as f32, (mz - z) as f32);
                return (Vec3::new(x as f32 + 0.5, (y + 1) as f32, z as f32 + 0.5), spatz::math::atan2(-dx, -dz));
            }
        }
    }
    (Vec3::new(mx as f32 + 0.5, (w.oberflaeche(mx, mz) + 1) as f32, mz as f32 + 0.5), 0.0)
}

/// Meer rund um die Insel (Oberfläche durchscheinend) und Meeresboden.
fn meer_netze() -> (Mesh, Mesh) {
    let mut boden = Mesh::new();
    let mut oben = Mesh::new();
    let r = 400.0;
    let (gx, gz) = (GX as f32, GZ as f32);
    // Vier Rechtecke um das Weltquadrat.
    let teile = [(-r, -r, gx + r, 0.0), (-r, gz, gx + r, gz + r), (-r, 0.0, 0.0, gz), (gx, 0.0, gx + r, gz)];
    for (m, y, farbe) in [(&mut boden, 6.0, 0xC9B880u32), (&mut oben, WASSER as f32, 0x2E78D2)] {
        for &(x0, z0, x1, z1) in &teile {
            let a = m.vertex(Vec3::new(x0, y, z0));
            let b = m.vertex(Vec3::new(x0, y, z1));
            let c = m.vertex(Vec3::new(x1, y, z1));
            let d = m.vertex(Vec3::new(x1, y, z0));
            m.quad(a, b, c, d, hex_farbe(farbe));
        }
        m.compute_bounds();
    }
    (boden, oben)
}

/// Z21: lassen sich diese Bytes als Spielstand laden? (Wahl zwischen der
/// Datei und ihrer Sicherung beim Start)
pub fn stand_gueltig(bytes: &[u8]) -> bool {
    welt::Welt::laden(bytes).is_some()
}

impl Wuerfelwelt {
    /// Neue Welt oder gespeicherter Stand (Bytes aus `speichern`).
    pub fn neu(spielstand: Option<&[u8]>) -> Self {
        Self::mit_groesse(spielstand, W, H)
    }

    /// Neue Welt mit 1280×800-Szene und entsprechend positionierter Steuerung.
    pub fn neu_nativ(spielstand: Option<&[u8]>) -> Self {
        Self::mit_groesse(spielstand, 1280, 800)
    }

    fn mit_groesse(spielstand: Option<&[u8]>, w: usize, h: usize) -> Self {
        let geladen = spielstand.and_then(Welt::laden);
        let (welt, rest) = match geladen {
            Some((w, rest)) => (w, Some(rest)),
            None => (Welt::erzeugen(0x5EED_2026), None),
        };
        let mut store = MeshStore::new();
        let mut netze = Vec::with_capacity((NX * NY * NZ) as usize);
        for _ in 0..NX * NY * NZ {
            netze.push(core::array::from_fn(|_| store.add(Mesh::new())));
        }
        let (boden, oben) = meer_netze();
        let meer_boden = store.add(boden);
        let meer = store.add(oben);
        let mut s = Self {
            groesse: (w, h),
            spieler: Spieler::new(Vec3::ZERO),
            welt,
            store,
            netze,
            meer,
            meer_boden,
            list: DrawList::new(),
            st: Steuerung::mit_groesse(w as i32, h as i32),
            zeit: 0.32,
            auswahl: 2,
            ziel: None,
            abbau: 0.0,
            abbau_pos: [0; 3],
            partikel: Vec::new(),
            ton: alloc::vec![AudioCmd::Song(None)],
            geaendert: false,
            speicher_t: 0.0,
            muss_speichern: false,
            name_t: 0.0,
            schritt_weg: 0.0,
            bauer: netz::Bauer::new(),
            zuletzt: None,
            autopilot: false,
            autopilot_t: 0.0,
            stufe: Stufe::neu(W, H, 2),
            sicht: 1.0,
        };
        let (pos, yaw) = startpunkt(&s.welt);
        s.spieler.pos = pos;
        s.spieler.yaw = yaw;
        if let Some(r) = rest {
            s.spieler_laden(r);
        }
        s.netze_bauen(usize::MAX);
        s
    }

    fn spieler_laden(&mut self, r: &[u8]) {
        let f = |i: usize| r.get(i * 4..i * 4 + 4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]));
        if let (Some(x), Some(y), Some(z), Some(yaw), Some(pitch), Some(zeit)) = (f(0), f(1), f(2), f(3), f(4), f(5))
            // Z21: nur endliche Werte in der Welt (NaN oder Riesenwerte ergaben
            // einen Spieler ohne Kollision, der so wieder gespeichert wurde);
            // sonst bleibt die Startposition
            && [x, y, z, yaw, pitch, zeit].iter().all(|v| v.is_finite())
            && (0.0..welt::GX as f32).contains(&x)
            && (0.0..welt::GZ as f32).contains(&z)
            && (-16.0..welt::GY as f32 + 64.0).contains(&y)
        {
            self.spieler.pos = Vec3::new(x, y, z);
            self.spieler.yaw = yaw;
            self.spieler.pitch = pitch;
            self.zeit = zeit - floor(zeit);
            if let Some(&a) = r.get(24) {
                self.auswahl = (a as usize).min(SLOTS - 1);
            }
            if r.get(25) == Some(&1) {
                self.spieler.fliegt = true;
                self.st.fliegt = true;
            }
        }
    }

    /// Bis zu `max` geänderte Abschnitte neu vernetzen (nächste zuerst).
    fn netze_bauen(&mut self, max: usize) {
        let p = self.spieler.pos;
        let nahe = self.zuletzt.unwrap_or(((p.x as i32) / ABSCHNITT, (p.y as i32) / ABSCHNITT, (p.z as i32) / ABSCHNITT));
        for _ in 0..max {
            let Some(a) = self.welt.schmutziger_abschnitt(nahe) else {
                self.zuletzt = None;
                break;
            };
            // In die bisherigen Netze bauen (deren Puffer bleiben erhalten).
            let ids = self.netze[abschnitt_index(a.0, a.1, a.2)];
            let mut n = netz::Abschnittsnetze::default();
            for (m, id) in n.alle_mut().into_iter().zip(&ids) {
                *m = core::mem::take(self.store.get_mut(*id));
            }
            netz::abschnitt_in(&self.welt, a, &mut self.bauer, &mut n);
            for (m, id) in n.alle_mut().into_iter().zip(&ids) {
                *self.store.get_mut(*id) = core::mem::take(m);
            }
        }
    }

    pub fn welt(&self) -> &Welt {
        &self.welt
    }

    pub fn spieler(&self) -> &Spieler {
        &self.spieler
    }

    /// Simulation: Tageszeit setzen (Bilder für Tests/Vorschau).
    pub fn setze_zeit(&mut self, zeit: f32) {
        self.zeit = zeit;
    }

    fn sfx(&mut self, s: Sfx) {
        self.ton.push(AudioCmd::Sfx(s));
    }

    fn kamera(&self) -> Camera {
        Camera { position: self.spieler.auge(), yaw: self.spieler.yaw, pitch: self.spieler.pitch, fov_y: 1.05, near: 0.06, far: himmel::NEBEL_ENDE * self.sicht }
    }

    fn abbauen(&mut self, t: Treffer) {
        let [x, y, z] = t.pos;
        if !self.welt.setzen(x, y, z, Block::Luft) {
            return;
        }
        self.zuletzt = Some((x / ABSCHNITT, y / ABSCHNITT, z / ABSCHNITT));
        self.sfx(Sfx::Abbauen);
        let farbe = t.block.farbe(Seite::Oben);
        for i in 0..14u32 {
            let r = |k: u32| welt::zufall((i * 7 + k) as i32, x + y * 3 + z * 7, 0xF00D) - 0.5;
            let c = 0.8 + r(5) * 0.4;
            let f = |s: u32| ((((farbe >> s) & 0xFF) as f32 * c).clamp(0.0, 255.0) as u32) << s;
            self.partikel.push(Partikel {
                pos: Vec3::new(x as f32 + 0.5 + r(1) * 0.8, y as f32 + 0.5 + r(2) * 0.8, z as f32 + 0.5 + r(3) * 0.8),
                vel: Vec3::new(r(1) * 4.0, 2.0 + r(4) * 3.0, r(3) * 4.0),
                leben: 0.5 + r(6) * 0.3,
                farbe: Color::hex(f(16) | f(8) | f(0)),
            });
        }
        self.geaendert = true;
    }

    fn setzen(&mut self, t: Treffer) {
        let [x, y, z] = [t.pos[0] + t.normale[0], t.pos[1] + t.normale[1], t.pos[2] + t.normale[2]];
        if !self.welt.drin(x, y, z) || self.spieler.beruehrt_block(x, y, z) {
            return;
        }
        if !matches!(self.welt.block(x, y, z), Block::Luft | Block::Wasser) {
            return;
        }
        if self.welt.setzen(x, y, z, LEISTE[self.auswahl]) {
            self.zuletzt = Some((x / ABSCHNITT, y / ABSCHNITT, z / ABSCHNITT));
            self.sfx(Sfx::Setzen);
            self.geaendert = true;
        }
    }

    fn spielstand(&self) -> Vec<u8> {
        let mut v = self.welt.aenderungen_bytes();
        let p = self.spieler.pos;
        for f in [p.x, p.y, p.z, self.spieler.yaw, self.spieler.pitch, self.zeit] {
            v.extend_from_slice(&f.to_le_bytes());
        }
        v.push(self.auswahl as u8);
        v.push(self.spieler.fliegt as u8);
        v
    }
}

impl Spiel for Wuerfelwelt {
    #[cfg_attr(target_os = "espidf", optimize(size))]
    fn update(&mut self, input: &Input, dt: f32) -> Wechsel {
        let dt = dt.clamp(0.0, 0.05);
        let mut e = self.st.update(input, dt);
        if self.autopilot {
            // Viel los: alle 0,25 s abwechselnd setzen und (gehalten) abbauen,
            // dabei langsam drehen – Netze werden laufend neu gebaut.
            self.autopilot_t += dt;
            self.spieler.pitch = -0.75;
            e.yaw = 0.35 * dt;
            let takt = (self.autopilot_t / 0.25) as u32;
            e.setzen = takt % 4 == 0 && ((self.autopilot_t - dt) / 0.25) as u32 != takt;
            e.abbauen = takt % 4 == 2 || takt % 4 == 3;
        }
        if let Some(s) = e.slot
            && s != self.auswahl
        {
            self.auswahl = s;
            self.name_t = 1.6;
            self.sfx(Sfx::MenuMove);
        }
        if e.fliegen_umschalten {
            self.spieler.fliegt = self.st.fliegt;
            self.sfx(Sfx::Whoosh);
        }
        self.spieler.yaw += e.yaw;
        self.spieler.pitch = (self.spieler.pitch + e.pitch).clamp(-1.5, 1.5);
        let war_am_boden = self.spieler.am_boden;
        self.spieler.schritt(&self.welt, Absicht { vor: e.vor, rechts: e.rechts, springen: e.springen, sinken: e.sinken }, dt);
        self.st.fliegt = self.spieler.fliegt;
        if self.spieler.weg - self.schritt_weg > 1.7 {
            self.schritt_weg = self.spieler.weg;
            self.sfx(Sfx::Schritt);
        }
        if !war_am_boden && self.spieler.am_boden {
            self.schritt_weg = self.spieler.weg;
        }
        // Ziel unter dem Fadenkreuz, abbauen (halten) und setzen.
        self.ziel = self.welt.strahl(self.spieler.auge(), self.spieler.blick(), REICHWEITE);
        match self.ziel {
            Some(t) if e.abbauen => {
                if t.pos != self.abbau_pos {
                    self.abbau_pos = t.pos;
                    self.abbau = 0.0;
                }
                self.abbau += dt;
                if self.abbau >= t.block.haerte() {
                    self.abbau = 0.0;
                    self.abbauen(t);
                }
            }
            _ => self.abbau = 0.0,
        }
        if e.setzen
            && let Some(t) = self.ziel
        {
            self.setzen(t);
        }
        // Höchstens zwei Abschnitte je Bild (gleichmässiger Takt beim Bauen).
        // (einer je Bild: zwei brauchten am Waveshare bis zu 19 ms, K366)
        self.netze_bauen(1);
        // Teilchen.
        for p in &mut self.partikel {
            p.vel.y -= 18.0 * dt;
            p.pos = p.pos + p.vel * dt;
            p.leben -= dt;
        }
        self.partikel.retain(|p| p.leben > 0.0);
        self.zeit += dt / himmel::TAG_SEKUNDEN;
        self.zeit -= floor(self.zeit);
        self.name_t = (self.name_t - dt).max(0.0);
        let soll = self.stufe.sicht as f32 / 100.0;
        self.sicht += (soll - self.sicht).clamp(-0.25 * dt, 0.25 * dt);
        self.speicher_t += dt;
        Wechsel::Bleiben
    }

    fn render_size(&self) -> (usize, usize) {
        self.groesse
    }

    fn touch_raster(&self) -> (u16, u16) {
        (W as u16, H as u16)
    }

    /// Das Vorbereiten (Kern 0, rund 26 ms) hängt an der Sichtweite, das
    /// Zeichnen (Kern 1) an der Auflösung und an der Zahl der Dreiecke:
    /// Zuerst wird der Nebel etwas dichter, dann die Szene kleiner, dann der
    /// Nebel noch dichter. Jeder zweite Bildwechsel ist fest; die volle Rate
    /// ist auf keinem Board zu schaffen. Erst wenn das alles nicht reicht,
    /// folgt jeder dritte – ohne wieder grösser zu werden, sonst springen
    /// Schärfe und Takt zugleich hin und her (Guition: 5 Wechsel in 1 s).
    fn stufen(&self, panel: (usize, usize)) -> Vec<Stufe> {
        let [voll, klein] = nativ::szenen(panel);
        let s = |(w, h), teiler, sicht| Stufe::neu(w, h, teiler).sicht(sicht);
        alloc::vec![s(voll, 2, 100), s(voll, 2, 88), s(klein, 2, 75), s(klein, 2, 62), s(klein, 3, 62)]
    }

    fn stufe(&mut self, s: Stufe) {
        self.groesse = s.szene;
        self.stufe = s;
    }

    fn bild(&mut self, fd: &mut FrameData, _perf: &Perf) {
        let (w, h) = self.groesse;
        let himmel_massstab = h as f32 / H as f32;
        let cam = self.kamera();
        let mut env = himmel::umgebung(self.zeit);
        env.fog_start *= self.sicht;
        env.fog_end *= self.sicht;
        let auge = cam.position;
        self.list.clear();
        let reichweite = himmel::NEBEL_ENDE * self.sicht + 12.0;
        let licht = himmel::tageslicht(self.zeit);
        let fest = DrawParams { unlit: true, tint: licht, ..DrawParams::OPAQUE };
        let durch = DrawParams { mode: DrawMode::Blend50, double_sided: true, ..fest };
        let leucht = DrawParams { unlit: true, ..DrawParams::OPAQUE };
        for az in 0..NZ {
            for ax in 0..NX {
                let (x0, z0) = ((ax * ABSCHNITT) as f32, (az * ABSCHNITT) as f32);
                let (mx, mz) = (x0 + 8.0 - auge.x, z0 + 8.0 - auge.z);
                if mx * mx + mz * mz > reichweite * reichweite {
                    continue;
                }
                for ay in 0..NY {
                    let y0 = (ay * ABSCHNITT) as f32;
                    let ids = self.netze[abschnitt_index(ax, ay, az)];
                    let s = ABSCHNITT as f32;
                    // Richtungsnetze, deren Flächen alle vom Auge abgewandt sind, entfallen.
                    let zu = [auge.x > x0 + 1.0, auge.x < x0 + s - 1.0, auge.y > y0 + 1.0, auge.y < y0 + s - 1.0, auge.z > z0 + 1.0, auge.z < z0 + s - 1.0];
                    for (k, id) in ids.iter().enumerate() {
                        if (k < 6 && !zu[k]) || self.store.get(*id).tris.is_empty() {
                            continue;
                        }
                        let params = match k {
                            0..6 => fest,
                            6 => durch,
                            _ => leucht,
                        };
                        self.list.push(*id, Mat4::IDENTITY, params);
                    }
                }
            }
        }
        // Meer und Meeresboden um die Insel.
        self.list.push(self.meer_boden, Mat4::IDENTITY, DrawParams { sort_bias: 1000.0, ..fest });
        self.list.push(self.meer, Mat4::IDENTITY, DrawParams { sort_bias: 1000.0, ..durch });
        for p in &self.partikel {
            self.list.sprite(p.pos, 0.14, p.farbe);
        }
        let (w, h) = self.stufe.szene;
        fd.szene_beginnen(&cam, &env, w, h, &self.store, &self.list);

        // Umriss des Zielblocks und Himmelskörper (Bildpunkte vorab).
        let umriss = self.ziel.and_then(|t| umriss_linien(fd, t.pos));
        let tag = himmel::tag(self.zeit);
        let mut sterne: Vec<(f32, f32, u32)> = Vec::new();
        if tag < 0.7 {
            for i in 0..70i32 {
                let a = welt::zufall(i, 1, 77) * core::f32::consts::TAU;
                let h = 0.12 + welt::zufall(i, 2, 77) * 0.85;
                let d = Vec3::new(cos(a) * (1.0 - h * h).max(0.0), h, sin(a) * (1.0 - h * h).max(0.0)).normalize_or_zero();
                if self.welt.strahl(auge, d, 40.0).is_some() {
                    continue;
                }
                if let Some((x, y, _)) = fd.projizieren(auge + d * 100.0) {
                    sterne.push((x, y, ((1.0 - tag / 0.7) * 26.0) as u32 + (welt::zufall(i, 3, 77) * 6.0) as u32));
                }
            }
        }
        let sonne = himmel::sonne(self.zeit);
        let mut scheiben: Vec<(f32, f32, f32, u32, u32)> = Vec::new();
        for (dir, farbe, r, ist_sonne) in [(sonne, 0xFFF4C8u32, 15.0f32, true), (sonne * -1.0, 0xE8EEFF, 11.0, false)] {
            if dir.y < -0.08 || self.welt.strahl(auge, dir, 40.0).is_some() {
                continue;
            }
            let staerke = if ist_sonne { 1.0 } else { 1.0 - tag };
            if staerke < 0.05 {
                continue;
            }
            if let Some((x, y, _)) = fd.projizieren(auge + dir * 100.0) {
                scheiben.push((x, y, r * himmel_massstab, farbe, (staerke * 32.0) as u32));
            }
        }

        let st = &self.st;
        let auswahl = self.auswahl;
        let abbau = self.ziel.map(|t| (self.abbau / t.block.haerte()).min(1.0)).unwrap_or(0.0);
        let name_t = self.name_t;
        let unter_wasser = self.welt.block(auge.x as i32, auge.y as i32, auge.z as i32) == Block::Wasser;
        fd.szene_abschliessen(&self.store, &self.list, &mut |c: &mut Canvas| {
            for &(x, y, r, farbe, a) in &scheiben {
                c.mix_disc(x, y, r * 2.2, hex(farbe), a / 6);
                c.mix_disc(x, y, r, hex(farbe), a);
            }
            for &(x, y, a) in &sterne {
                c.mix_disc(x, y, 1.3 * himmel_massstab, hex(0xFFFFFF), a.min(32));
            }
            if unter_wasser {
                mix_rect(c, 0, 0, w as i32, h as i32, hex(0x1A4A9A), 14);
            }
            if let Some(l) = &umriss {
                for &(a, b) in l {
                    linie(c, a, b, hex(0x101014), 1.3);
                }
            }
            fadenkreuz(c, abbau, w, h);
            leiste(c, auswahl, w, h);
            if name_t > 0.0 {
                let a = (name_t / 0.4).min(1.0);
                mix_rect(c, w as i32 / 2 - 70, h as i32 - 72, 140, 20, hex(0x101018), (a * 20.0) as u32);
                c.text_centered(w as i32 / 2, h as i32 - 67, LEISTE[auswahl].name(), hex(0xFFFFFF), hex(0x000000), 1);
            }
            st.zeichne(c);
        });
    }

    fn ton(&mut self, f: &mut dyn FnMut(AudioCmd)) {
        for c in self.ton.drain(..) {
            f(c);
        }
    }

    #[cfg_attr(target_os = "espidf", optimize(size))]
    fn speichern(&mut self) -> Option<Vec<u8>> {
        if self.muss_speichern || (self.geaendert && self.speicher_t > 20.0) {
            self.muss_speichern = false;
            self.geaendert = false;
            self.speicher_t = 0.0;
            return Some(self.spielstand());
        }
        None
    }

    fn beenden(&mut self) {
        self.muss_speichern = true;
    }

    /// Fester Takt: gleichmässiger als ein schwankender.
    fn bildrate_teiler(&self) -> u32 {
        self.stufe.teiler
    }
}

/// Bildschirmlinien der 12 Kanten eines Blocks (nur, wenn alle Ecken vor
/// der Kamera liegen); leicht vergrössert gegen Flimmern auf den Flächen.
fn umriss_linien(fd: &FrameData, p: [i32; 3]) -> Option<Vec<((f32, f32), (f32, f32))>> {
    let e = 0.004;
    let mut ecken = [(0.0f32, 0.0f32); 8];
    for (i, ecke) in ecken.iter_mut().enumerate() {
        let d = |b: usize| if i & b != 0 { 1.0 + e } else { -e };
        let v = Vec3::new(p[0] as f32 + d(1), p[1] as f32 + d(2), p[2] as f32 + d(4));
        let (x, y, _) = fd.projizieren(v)?;
        *ecke = (x, y);
    }
    let mut l = Vec::with_capacity(12);
    for i in 0..8usize {
        for b in [1usize, 2, 4] {
            if i & b == 0 {
                l.push((ecken[i], ecken[i | b]));
            }
        }
    }
    Some(l)
}

/// Rechteck mit Deckkraft `t` (0..=32).
fn mix_rect(c: &mut Canvas, x: i32, y: i32, w: i32, h: i32, farbe: u16, t: u32) {
    c.tint_rect(x, y, w, h, farbe, t);
}

/// Linie als schmales Viereck.
fn linie(c: &mut Canvas, a: (f32, f32), b: (f32, f32), farbe: u16, dicke: f32) {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let l = spatz::math::sqrt(dx * dx + dy * dy);
    if l < 0.5 || l > 2000.0 {
        return;
    }
    let (nx, ny) = (-dy / l * dicke * 0.5, dx / l * dicke * 0.5);
    c.fill_poly(&[(a.0 + nx, a.1 + ny), (b.0 + nx, b.1 + ny), (b.0 - nx, b.1 - ny), (a.0 - nx, a.1 - ny)], farbe);
}

fn fadenkreuz(c: &mut Canvas, abbau: f32, w: usize, h: usize) {
    let (x, y) = (w as i32 / 2, h as i32 / 2);
    let dunkel = hex(0x000000);
    let weiss = hex(0xFFFFFF);
    mix_rect(c, x - 9, y - 2, 18, 4, dunkel, 12);
    mix_rect(c, x - 2, y - 9, 4, 18, dunkel, 12);
    c.fill_rect(x - 8, y - 1, 16, 2, weiss);
    c.fill_rect(x - 1, y - 8, 2, 16, weiss);
    if abbau > 0.0 {
        mix_rect(c, x - 16, y + 14, 32, 5, dunkel, 20);
        c.fill_rect(x - 15, y + 15, (30.0 * abbau) as i32, 3, hex(0xFFB070));
    }
}

/// Kleiner Würfel (Draufsicht schräg) als Symbol eines Blocks.
pub fn wuerfel_symbol(c: &mut Canvas, cx: f32, cy: f32, a: f32, b: Block) {
    let k = |f: u32, m: f32| {
        let g = |s: u32| ((((f >> s) & 0xFF) as f32 * m).clamp(0.0, 255.0) as u32) << s;
        hex(g(16) | g(8) | g(0))
    };
    let (o, s) = (b.farbe(Seite::Oben), b.farbe(Seite::Mantel));
    let h = a * 0.5;
    c.fill_poly(&[(cx - a, cy - h), (cx, cy - a), (cx + a, cy - h), (cx, cy)], k(o, 1.08));
    c.fill_poly(&[(cx - a, cy - h), (cx, cy), (cx, cy + a), (cx - a, cy + h)], k(s, 0.82));
    c.fill_poly(&[(cx + a, cy - h), (cx, cy), (cx, cy + a), (cx + a, cy + h)], k(s, 0.64));
}

fn leiste(c: &mut Canvas, auswahl: usize, w: usize, h: usize) {
    for (i, &b) in LEISTE.iter().enumerate() {
        let (x, y, w, h) = slot_rechteck_mit(i, w as i32, h as i32);
        let an = i == auswahl;
        c.tafel(x, y, w, h, 6.0, hex(0x101018), if an { 24 } else { 18 });
        wuerfel_symbol(c, (x + w / 2) as f32, (y + h / 2 + 1) as f32, 10.0, b);
        let rand = if an { hex(0xFFFFFF) } else { hex(0x505060) };
        c.tafel_rand(x, y, w, h, 6.0, if an { 2.0 } else { 1.0 }, rand, 32);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f32 = 1.0 / 55.0;

    #[test]
    fn z21_kaputter_spielstand_laedt_nichts_unsinniges() {
        let frisch = Wuerfelwelt::neu(None);
        let start = frisch.spieler.pos;
        let mut gut = frisch.spielstand();
        let n = u32::from_le_bytes(gut[8..12].try_into().unwrap()) as usize;
        let rest = 12 + 4 * n;
        // NaN und Riesenwerte als Position: die Startposition bleibt
        for wert in [f32::NAN, f32::INFINITY, 1e30, -5000.0] {
            let mut d = gut.clone();
            d[rest..rest + 4].copy_from_slice(&wert.to_le_bytes());
            let w = Wuerfelwelt::neu(Some(&d));
            assert_eq!(w.spieler.pos, start, "x = {wert}");
            assert!(stand_gueltig(&d));
        }
        // unbekannte Blockart in den Änderungen: ignoriert
        gut[8..12].copy_from_slice(&1u32.to_le_bytes());
        gut.truncate(12);
        gut.extend_from_slice(&[5, 0, 0, 200]);
        let (w, _) = Welt::laden(&gut).expect("lädt");
        assert!(w.aenderungen_bytes().len() == 12, "keine Änderung übernommen");
        // Anzahl, die mal 4 über 32 Bit hinausläuft: kein Stand
        let mut d = gut.clone();
        d[8..12].copy_from_slice(&0x4000_0001u32.to_le_bytes());
        assert!(!stand_gueltig(&d));
    }

    /// Eine sparsamere Stufe rückt den Nebel langsam heran und spart
    /// Dreiecke; zurück ist wieder alles zu sehen.
    #[test]
    fn stufe_aendert_szene_und_sichtweite() {
        let mut w = Wuerfelwelt::neu(None);
        let stufen = w.stufen((1280, 720));
        assert!(stufen.iter().all(|s| s.teiler >= 2), "die volle Rate ist nicht zu schaffen");
        let mut fd = FrameData::new();
        let mut prims = |w: &mut Wuerfelwelt, s: Stufe| {
            w.stufe(s);
            let vorher = w.sicht;
            w.update(&Input::default(), DT);
            assert!((w.sicht - vorher).abs() < 0.01, "kein Sprung");
            for _ in 0..180 {
                w.update(&Input::default(), DT);
            }
            assert_eq!(w.render_size(), s.szene);
            w.bild(&mut fd, &Perf::default());
            fd.prims()
        };
        let viel = prims(&mut w, stufen[0]);
        let wenig = prims(&mut w, *stufen.last().unwrap());
        assert!(wenig * 100 < viel * 90, "{wenig} von {viel} Dreiecken");
        assert_eq!(prims(&mut w, stufen[0]), viel);
    }

    /// Im Messlauf baut und gräbt der Autopilot, aber die Welt des Nutzers
    /// wird nicht geschrieben – auch nicht beim Verlassen.
    #[test]
    fn messlauf_speichert_nichts() {
        let mut w = Wuerfelwelt::neu(None);
        w.autopilot = true;
        let mut r = konsole::Rahmen::new(alloc::boxed::Box::new(w));
        r.messlauf();
        for _ in 0..33 * 70 {
            r.update(&Input::default(), 1.0 / 33.0);
            assert_eq!(r.speichern(), None);
        }
        r.beenden();
        assert_eq!(r.speichern(), None);
    }

    #[test]
    fn startet_auf_der_insel_und_zeichnet() {
        let mut w = Wuerfelwelt::neu(None);
        assert_eq!(w.render_size(), (640, 360));
        assert_eq!(w.touch_raster(), (640, 360));
        for _ in 0..60 {
            w.update(&Input::default(), DT);
        }
        assert!(w.spieler.am_boden, "steht");
        let mut fd = FrameData::new();
        w.bild(&mut fd, &Perf::default());
        assert!(fd.prims() > 200, "Gelände sichtbar ({})", fd.prims());
    }

    #[test]
    fn native_szene_wird_in_streifen_und_vollbild_gleich_gezeichnet() {
        use pudding_core::present::Layout;
        use pudding_core::render::{Scratch, Target};

        let mut welt = Wuerfelwelt::neu_nativ(None);
        assert_eq!(welt.render_size(), (1280, 800));
        assert_eq!(welt.touch_raster(), (1280, 800));
        let mut fd = FrameData::new();
        welt.bild(&mut fd, &Perf::default());
        assert!(fd.prims() > 200);
        let (w, h) = welt.render_size();
        let mut referenz = alloc::vec![0; w * h];
        let mut bild = alloc::vec![0; w * h];
        let mut tiefe = alloc::vec![0; w * h];
        let mut scratch = Scratch::default();
        fd.render_band(&mut scratch, &mut Target::new(&mut referenz, &mut tiefe, w, h));
        let layout = Layout::new(w, h, h, w, false);
        for k in 0..layout.strips() {
            let (y0, y1) = layout.strip(k);
            let mut ziel = Target { color: &mut bild[y0 * w..y1 * w], depth: &mut tiefe[y0 * w..y1 * w], w, h, row0: y0 };
            fd.render_band(&mut scratch, &mut ziel);
        }
        assert_eq!(bild, referenz);
        assert_eq!(bild[(h / 2) * w + w / 2], hex(0xFFFFFF), "Fadenkreuz in der Bildschirmmitte");
        let (x, y, _, _) = slot_rechteck_mit(2, w as i32, h as i32);
        assert_eq!(bild[y as usize * w + x as usize], hex(0xFFFFFF), "ausgewähltes Feld an der Touchposition");
        assert!(bild.iter().any(|&p| p != bild[0]));
    }

    #[test]
    fn nativer_wasserfilter_deckt_den_ganzen_bildschirm() {
        use pudding_core::render::{Scratch, Target};

        let mut welt = Wuerfelwelt::neu_nativ(None);
        welt.spieler.pos = Vec3::new(0.5, 11.6, 0.5);
        assert_eq!(welt.welt.block(0, 13, 0), Block::Wasser);
        let mut fd = FrameData::new();
        let mut scratch = Scratch::default();
        let mut unter_wasser = alloc::vec![0; 1280 * 800];
        let mut ohne_filter = alloc::vec![0; 1280 * 800];
        let mut tiefe = alloc::vec![0; 1280 * 800];
        welt.bild(&mut fd, &Perf::default());
        fd.render_band(&mut scratch, &mut Target::new(&mut unter_wasser, &mut tiefe, 1280, 800));
        assert!(welt.welt.setzen(0, 13, 0, Block::Luft));
        welt.bild(&mut fd, &Perf::default());
        fd.render_band(&mut scratch, &mut Target::new(&mut ohne_filter, &mut tiefe, 1280, 800));
        for (x, y) in [(200, 100), (1000, 100), (200, 600), (1000, 600)] {
            assert_ne!(unter_wasser[y * 1280 + x], ohne_filter[y * 1280 + x], "Wasserfilter bei ({x}, {y})");
        }
    }

    #[test]
    fn setzen_abbauen_und_speichern() {
        setzen_abbauen_und_speichern_mit(Wuerfelwelt::neu(None));
    }

    #[test]
    fn nativ_setzen_abbauen_und_speichern() {
        setzen_abbauen_und_speichern_mit(Wuerfelwelt::neu_nativ(None));
    }

    fn setzen_abbauen_und_speichern_mit(mut w: Wuerfelwelt) {
        let (breite, hoehe) = w.render_size();
        let aktion = |x: u16, y: u16| Input::touch_at(x + (breite - W) as u16, y + (hoehe - H) as u16);
        for _ in 0..60 {
            w.update(&Input::default(), DT);
        }
        // Schräg nach unten: Boden zwei, drei Felder voraus.
        w.spieler.pitch = -0.6;
        w.update(&Input::default(), DT);
        let boden = w.ziel.expect("Boden im Blick");
        // Ziegel wählen und setzen.
        let (x, y, ww, hh) = slot_rechteck_mit(3, breite as i32, hoehe as i32);
        w.update(&Input::touch_at((x + ww / 2) as u16, (y + hh / 2) as u16), DT);
        w.update(&Input::default(), DT);
        w.update(&aktion(590, 214), DT);
        w.update(&Input::default(), DT);
        let p = [boden.pos[0] + boden.normale[0], boden.pos[1] + boden.normale[1], boden.pos[2] + boden.normale[2]];
        assert_eq!(w.welt.block(p[0], p[1], p[2]), Block::Ziegel, "gesetzt");
        // Abbauen halten (Ziegel: 0,9 s), danach loslassen.
        for _ in 0..52 {
            w.update(&aktion(520, 262), DT);
        }
        w.update(&Input::default(), DT);
        assert_eq!(w.welt.block(p[0], p[1], p[2]), Block::Luft, "abgebaut");
        assert!(w.welt.block(boden.pos[0], boden.pos[1], boden.pos[2]).fest(), "Boden noch da");
        // Nochmal setzen, speichern, laden.
        w.update(&aktion(590, 214), DT);
        w.update(&Input::default(), DT);
        assert_eq!(w.welt.block(p[0], p[1], p[2]), Block::Ziegel);
        w.beenden();
        let bytes = w.speichern().expect("Spielstand");
        for v in [Wuerfelwelt::neu(Some(&bytes)), Wuerfelwelt::neu_nativ(Some(&bytes))] {
            assert_eq!(v.welt.block(p[0], p[1], p[2]), Block::Ziegel);
            assert!((v.spieler.pos.x - w.spieler.pos.x).abs() < 1e-4, "Position geladen");
            assert_eq!(v.auswahl, 3);
        }
    }
}
