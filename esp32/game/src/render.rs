//! 3D-Renderer für den Mikrocontroller: RGB565-Farbe, 16-Bit-Tiefe,
//! Zeilenstreifen.
//!
//! Gleicher Aufbau wie der PC-Renderer der Engine (Top-Left-Füllregel,
//! 16.16-Fixpunkt-Kanten, Tiefe = near/w, Near- und Guard-Band-Clipping),
//! aber auf den Mikrocontroller zugeschnitten:
//!
//! * 2 Byte Farbe + 2 Byte Tiefe pro Pixel.
//! * **Zwei Kerne:** Das Bild wird in Zeilenstreifen geteilt ([`Target::split`]).
//!   Der [`Renderer`] hält nur, was für den ganzen Frame gilt (Kamera,
//!   sortierte Zeichenliste) und wird beim Zeichnen nur gelesen; jeder Kern
//!   bringt seinen eigenen Arbeitsspeicher ([`Scratch`]) mit. Pro Objekt wird
//!   beim Sortieren die Bildschirmhöhe abgeschätzt, damit jeder Streifen nur
//!   die Objekte zeichnet, die ihn berühren.
//! * **Nebel pro Dreieck** statt pro Pixel (kein eigener Nachbearbeitungs-
//!   durchlauf), der Himmel wird beim Löschen gleich mit gezeichnet.

use crate::nativ;
use crate::gfx;
use crate::vektor::fuellen;
use alloc::vec::Vec;
use spatz::color::Color;
use spatz::math::{Frustum, Mat4, Vec3, Vec4, tan};
use spatz::render::clip::{ClipPlane, ClipVertex, MAX_CLIP_VERTS, clip_polygon};
use spatz::render::{Camera, DrawList, DrawMode, DrawParams, Environment, Mesh, MeshStore, Sprite};

use core::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, Ordering::Relaxed};

/// Grösste Zahl aufbereiteter Dreiecke, für die vorab Platz geschaffen wird
/// (eine grosse Zuteilung – landet auf dem ESP32 im PSRAM statt den knappen
/// internen RAM schrittweise zu füllen).
pub const MAX_PRIMS: usize = 4096;

/// Optionale Taktuhr für Messungen auf dem Gerät ([`set_profile_clock`]).
static PROFILE_CLOCK: AtomicPtr<()> = AtomicPtr::new(core::ptr::null_mut());
/// Takte in [`Renderer::build`]: Vertices transformieren, Dreiecke
/// (Beleuchten, Clippen, Einrichten); dazu bearbeitete Dreiecke.
/// [3] Takte im Beleuchten, [4] im Einrichten + Ablegen, [5] ausgegebene
/// Dreiecke; [6] Takte für geclippte Dreiecke, [7] deren Anzahl, [8] Objekte
/// (Messung).
pub static BUILD_PROFILE: [AtomicU32; 9] = [const { AtomicU32::new(0) }; 9];
/// Takte beim Zeichnen der Streifen (beide Kerne zusammen): Löschen,
/// Dreiecke, HUD/Menü; dazu gefüllte Zeilenstücke und Pixel.
pub static RENDER_PROFILE: [AtomicU32; 5] = [const { AtomicU32::new(0) }; 5];

/// Zeitstempel der Profil-Uhr (0 ohne Uhr).
#[inline(always)]
pub fn profile_clock() -> u32 {
    clock()
}

/// Setzt die Taktuhr für [`BUILD_PROFILE`] (z. B. den Zyklenzähler der CPU).
pub fn set_profile_clock(f: fn() -> u32) {
    PROFILE_CLOCK.store(f as *mut (), Relaxed);
}

#[inline(always)]
fn clock() -> u32 {
    let p = PROFILE_CLOCK.load(Relaxed);
    if p.is_null() {
        return 0;
    }
    // SAFETY: nur über `set_profile_clock` mit einem `fn() -> u32` gesetzt.
    let f: fn() -> u32 = unsafe { core::mem::transmute(p) };
    f()
}

/// Tiefe `near/w ∈ (0, 1]` als 8.8-Fixpunkt eines `u16` (intern i32).
const DEPTH_ONE: f32 = 65535.0 * 256.0;
/// Guard-Band: Faktor auf die halbe Bildgrösse, ab dem geclippt wird.
const GUARD: f32 = 3.0;

const F_NEAR: u8 = 1;
const F_LEFT: u8 = 2;
const F_RIGHT: u8 = 4;
const F_TOP: u8 = 8;
const F_BOTTOM: u8 = 16;
const F_GUARD: u8 = 32;
const REJECT: u8 = F_NEAR | F_LEFT | F_RIGHT | F_TOP | F_BOTTOM;
const CLIP: u8 = F_NEAR | F_GUARD;

/// Ziel eines Frames (oder ein Zeilenstreifen davon): Farbe und Tiefe.
///
/// `color`/`depth` enthalten die Zeilen ab `row0` eines Bildes der Grösse
/// `w`×`h`.
pub struct Target<'a> {
    pub color: &'a mut [u16],
    pub depth: &'a mut [u16],
    pub w: usize,
    pub h: usize,
    pub row0: usize,
}

impl<'a> Target<'a> {
    /// Ganzes Bild.
    pub fn new(color: &'a mut [u16], depth: &'a mut [u16], w: usize, h: usize) -> Self {
        assert!(color.len() >= w * h && depth.len() >= w * h, "Puffer zu klein");
        Self { color: &mut color[..w * h], depth: &mut depth[..w * h], w, h, row0: 0 }
    }

    /// Enthaltene Zeilen `[y0, y1)`.
    pub fn rows(&self) -> (usize, usize) {
        (self.row0, (self.row0 + self.color.len() / self.w.max(1)).min(self.h))
    }

    /// Teilt bei Zeile `y` in zwei Streifen (z. B. einen je Kern).
    pub fn split(self, y: usize) -> (Target<'a>, Target<'a>) {
        let (y0, y1) = self.rows();
        let y = y.clamp(y0, y1);
        let k = (y - y0) * self.w;
        let (c0, c1) = self.color.split_at_mut(k);
        let (d0, d1) = self.depth.split_at_mut(k);
        let (w, h) = (self.w, self.h);
        (Target { color: c0, depth: d0, w, h, row0: y0 }, Target { color: c1, depth: d1, w, h, row0: y })
    }
}

/// Arbeitsspeicher eines zeichnenden Kerns (projizierte Vertices, Zähler).
#[derive(Default)]
pub struct Scratch {
    verts: Vec<Vert>,
    band: (i32, i32),
    frame: u32,
    pub stats: Stats,
}

impl Scratch {
    /// Mit Platz für das grösste Mesh.
    pub fn with_capacity(max_vertices: usize) -> Self {
        Self { verts: Vec::with_capacity(max_vertices), ..Self::default() }
    }
}

/// Zähler pro Frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub objects: u32,
    pub objects_drawn: u32,
    pub tris_drawn: u32,
    /// Gefüllte Zeilenstücke und Pixel (inkl. verdeckter).
    pub rows: u32,
    pub px: u32,
}

/// (32 Byte: Eine Verschiebung findet den Platz, keiner liegt in zwei Zeilen
/// des Caches.)
#[derive(Clone, Copy, Debug, Default)]
#[repr(align(32))]
struct Vert {
    x: f32,
    y: f32,
    w: f32,
    sx: f32,
    sy: f32,
    z: f32,
    f: u8,
}

/// Was beim Aufbereiten für ein ganzes Netz gilt: Zeilen der Abbildung, Licht
/// und Oben in seinem Raum, Umlaufsinn der Vorderseiten.
struct Lage {
    mx: Vec4,
    my: Vec4,
    mw: Vec4,
    lm: Vec3,
    um: Vec3,
    front_sign: f32,
}

#[derive(Clone, Copy, Debug, Default)]
struct Sv {
    x: f32,
    y: f32,
    z: f32,
}

/// Vorsortierter Eintrag der Zeichenliste.
#[derive(Clone, Copy, Debug)]
struct Entry {
    depth: f32,
    item: u32,
    y0: i16,
    y1: i16,
}

/// Nach Tiefe, gleich tiefe wie in der Liste (Shellsort: `sort_unstable_by`
/// brauchte am Board 4,5 KB Programm, für rund hundert Objekte).
fn ordnen(v: &mut [Entry]) {
    let mut schritt = 1;
    while schritt < v.len() / 3 {
        schritt = 3 * schritt + 1;
    }
    while schritt > 0 {
        for i in schritt..v.len() {
            let e = v[i];
            let mut j = i;
            while j >= schritt && v[j - schritt].depth.total_cmp(&e.depth).then(v[j - schritt].item.cmp(&e.item)).is_gt() {
                v[j] = v[j - schritt];
                j -= schritt;
            }
            v[j] = e;
        }
        schritt /= 3;
    }
}

pub struct Renderer {
    w: usize,
    h: usize,
    cx: f32,
    cy: f32,
    focal: f32,
    near: f32,
    far: f32,
    rx: Vec4,
    ry: Vec4,
    rw: Vec4,
    cam_pos: Vec3,
    cam_fwd: Vec3,
    frustum: Frustum,
    env: Environment,
    fog_on: bool,
    fog_color: Color,
    /// 1 / (Nebelende − Nebelanfang).
    fog_inv: f32,
    sky: Vec<u16>,
    order: Vec<Entry>,
    frame: u32,
    /// Objekte in der Zeichenliste (nach dem Sortieren).
    pub objects: u32,
    /// Vorbereitete Dreiecke des Frames ([`Renderer::build`]) in
    /// Zeichenreihenfolge; `pass_start` = Beginn von Opak, Schatten,
    /// Durchscheinend und Ende.
    prims: Vec<Prim>,
    /// Zeilen `[y0, y1)` je Dreieck (kompakt, für den Streifentest).
    prim_rows: Vec<(i16, i16)>,
    /// Je Band aus [`BIN_ROWS`] Zeilen die Dreiecke, die es berühren (in
    /// Zeichenreihenfolge): `bin_idx[bin_start[b]..bin_start[b + 1]]`. Ein
    /// Streifen innerhalb eines Bandes prüft nur diese statt aller.
    bin_start: Vec<u32>,
    bin_fill: Vec<u32>,
    bin_idx: Vec<u16>,
    pass_start: [usize; 4],
    build_verts: Vec<Vert>,
    /// Abtönung des ganzen Bildes (Farbe, Anteil 0..=32), die sonst als
    /// Rechteck über das fertige Bild gelegt würde (Menüs, Pause, Tod):
    /// Dreiecke, Himmel und Partikel bekommen sie gleich beim Aufbereiten
    /// (siehe [`Renderer::set_tint`]).
    tint: Option<(u16, u32)>,
    /// Partikel des Frames (Kopie aus der Zeichenliste beim Aufbereiten –
    /// gezeichnet wird, während das Spiel schon weiterläuft).
    sprites: Vec<Sprite>,
    /// Dieselben Partikel einmal je Bild projiziert (Bildschirmrechteck,
    /// Tiefe, Farbe) – die Streifen prüfen nur noch die Zeilen.
    sprite_prims: Vec<SpritePrim>,
    /// Frame, für den `prims` gilt.
    built: u32,
}

/// Partikel im Bild: Rechteck [x0, x1) × [y0, y1), Tiefe, fertige Farbe.
#[derive(Clone, Copy, Debug)]
struct SpritePrim {
    x0: i16,
    x1: i16,
    y0: i16,
    y1: i16,
    z: u16,
    c: u16,
}

/// Fortlaufende Frame-Nummer über alle Renderer (die Firmware wechselt
/// zwischen zweien ab; `Scratch` erkennt so jeden neuen Frame).
static FRAME_SEQ: AtomicU32 = AtomicU32::new(1);

impl Renderer {
    /// Platz für `max_items` Zeichenaufrufe vorab.
    pub fn new(max_items: usize) -> Self {
        Self {
            w: gfx::W,
            h: gfx::H,
            cx: gfx::W as f32 * 0.5,
            cy: gfx::H as f32 * 0.5,
            focal: 1.0,
            near: 0.1,
            far: 100.0,
            rx: Vec4::default(),
            ry: Vec4::default(),
            rw: Vec4::default(),
            cam_pos: Vec3::ZERO,
            cam_fwd: Vec3::new(0.0, 0.0, -1.0),
            frustum: Frustum::default(),
            env: Environment::default(),
            fog_on: false,
            fog_color: Color::hex(0xFFD8EC),
            fog_inv: 0.0,
            sky: Vec::with_capacity(gfx::MAX_H),
            order: Vec::with_capacity(max_items),
            frame: 0,
            objects: 0,
            prims: Vec::with_capacity(MAX_PRIMS),
            prim_rows: Vec::with_capacity(MAX_PRIMS),
            bin_start: Vec::with_capacity(64),
            bin_fill: Vec::with_capacity(64),
            bin_idx: Vec::with_capacity(4 * MAX_PRIMS),
            pass_start: [0; 4],
            build_verts: Vec::with_capacity(crate::app::MAX_MESH_VERTICES),
            sprites: Vec::with_capacity(1024),
            sprite_prims: Vec::with_capacity(1024),
            tint: None,
            built: u32::MAX,
        }
    }

    /// Kamera und Umgebung für den Frame setzen.
    pub fn begin(&mut self, cam: &Camera, env: &Environment, w: usize, h: usize) {
        self.w = w;
        self.h = h;
        self.cx = w as f32 * 0.5;
        self.cy = h as f32 * 0.5;
        let tan_y = tan(cam.fov_y * 0.5);
        // Füllt die Szene ein Display mit anderem Seitenverhältnis (512×320
        // auf 800×480), sind ihre Punkte nicht quadratisch.
        let quer = nativ::panel().map_or(1.0, |p| nativ::punkt_verhaeltnis((w, h), p));
        let tan_x = tan_y * w as f32 / (h as f32 * quer);
        self.focal = self.cy / tan_y;
        self.near = cam.near;
        self.fog_on = env.fog && env.fog_end > env.fog_start;
        self.far = if self.fog_on { cam.far.min(env.fog_end) } else { cam.far };
        let (r, u, f) = cam.basis();
        let p = cam.position;
        self.rx = Vec4::new(r.x, r.y, r.z, -r.dot(p)) * (self.focal * quer);
        self.ry = Vec4::new(u.x, u.y, u.z, -u.dot(p)) * -self.focal;
        self.rw = Vec4::new(f.x, f.y, f.z, -f.dot(p));
        self.cam_pos = p;
        self.cam_fwd = f;
        self.frustum = Frustum::new(p, r, u, f, tan_x, tan_y, cam.near, self.far);
        self.env = *env;
        self.fog_color = env.sky_color(0.02);
        self.fog_inv = if self.fog_on { 1.0 / (env.fog_end - env.fog_start) } else { 0.0 };
        self.sky.clear();
        for y in 0..h {
            let d = f * self.focal + u * (self.cy - (y as f32 + 0.5));
            self.sky.push(gfx::from_color(env.sky_color(d.y / d.length())));
        }
        self.frame = FRAME_SEQ.fetch_add(1, Relaxed);
        self.objects = 0;
        self.tint = None;
    }

    /// Bildgrösse des aktuellen Frames.
    pub fn size(&self) -> (usize, usize) {
        (self.w, self.h)
    }

    /// Flaches Bild ohne 3D-Szene (2D-Spiele): nur der Hintergrund
    /// `himmel(y)` je Zeile; Dreiecke und Partikel leer, gilt als aufbereitet.
    pub fn begin_flat(&mut self, w: usize, h: usize, himmel: &dyn Fn(usize) -> u16) {
        self.w = w;
        self.h = h;
        self.sky.clear();
        self.sky.extend((0..h).map(himmel));
        self.frame = FRAME_SEQ.fetch_add(1, Relaxed);
        self.objects = 0;
        self.tint = None;
        self.order.clear();
        self.prims.clear();
        self.prim_rows.clear();
        self.sprites.clear();
        self.pass_start = [0; 4];
        self.fill_bins();
        self.built = self.frame;
    }

    /// Tönt das ganze Bild dieses Frames: `mix(·, c, t)` auf jede Farbe von
    /// Dreiecken, Himmel und Partikeln statt auf jedes Pixel; Schatten mischen
    /// dann mit dem getönten Schwarz. Nach [`Renderer::begin`], vor
    /// [`Renderer::build`].
    pub fn set_tint(&mut self, tint: Option<(u16, u32)>) {
        self.tint = tint;
        if let Some((c, t)) = tint {
            for s in &mut self.sky {
                *s = gfx::mix(*s, c, t);
            }
        }
    }

    /// Abtönung dieses Frames (Tests).
    pub fn tint(&self) -> Option<(u16, u32)> {
        self.tint
    }

    #[inline]
    fn tinted(&self, c: u16) -> u16 {
        match self.tint {
            Some((tc, t)) => gfx::mix(c, tc, t),
            None => c,
        }
    }

    /// Zahl der mit [`Renderer::build`] aufbereiteten Dreiecke.
    pub fn prim_count(&self) -> usize {
        self.prims.len()
    }

    /// Projiziert einen Weltpunkt in Pixel (`None` hinter der Kamera).
    pub fn project(&self, p: Vec3) -> Option<(f32, f32, f32)> {
        let v = Vec4::from_vec3(p, 1.0);
        let w = self.rw.dot(v);
        if w < self.near {
            return None;
        }
        Some((self.cx + self.rx.dot(v) / w, self.cy + self.ry.dot(v) / w, w))
    }

    /// Himmel in die Zeilen des Streifens und Tiefe dort löschen.
    #[inline(never)]
    pub fn clear(&self, t: &mut Target) {
        let (y0, y1) = t.rows();
        let n = (y1 - y0) * t.w;
        fuellen(&mut t.depth[..n], 0);
        for y in y0..y1 {
            let o = (y - y0) * t.w;
            fuellen(&mut t.color[o..o + t.w], self.sky[y]);
        }
    }

    /// Sortiert die Zeichenliste einmal pro Frame (opak vorne→hinten,
    /// Durchscheinendes hinten→vorne), verwirft Unsichtbares und schätzt die
    /// Bildzeilen jedes Objekts ab.
    pub fn sort(&mut self, store: &MeshStore, list: &DrawList) {
        self.order.clear();
        for (i, it) in list.items.iter().enumerate() {
            self.objects += 1;
            let mesh = store.get(it.mesh);
            let bs = mesh.bounds.transformed(&it.model);
            let depth = (bs.center - self.cam_pos).dot(self.cam_fwd);
            if depth > it.params.cull_distance || depth < it.params.cull_near {
                continue;
            }
            if !self.frustum.sphere_visible(&bs) {
                continue;
            }
            // Bildzeilen grob (konservativ) aus der Hüllkugel.
            let v = Vec4::from_vec3(bs.center, 1.0);
            let (w, y) = (self.rw.dot(v), self.ry.dot(v));
            let (y0, y1) = if w - bs.radius <= self.near {
                (0, self.h as i16)
            } else {
                let yc = self.cy + y / w;
                let e = bs.radius * self.focal / (w - bs.radius) + 2.0;
                (((yc - e) as i32).clamp(0, self.h as i32) as i16, ((yc + e) as i32 + 1).clamp(0, self.h as i32) as i16)
            };
            self.order.push(Entry { depth: depth + it.params.sort_bias, item: i as u32, y0, y1 });
        }
        ordnen(&mut self.order);
    }

    /// Bereitet alle Dreiecke des Frames einmal auf (transformieren, clippen,
    /// beleuchten, Kanten einrichten) – nach [`Renderer::sort`], vor dem
    /// Zeichnen der Streifen. Danach zeichnet [`Renderer::draw`] je Streifen
    /// nur noch die Pixelzeilen der Dreiecke, die ihn berühren (statt jedes
    /// Objekt pro Streifen neu durchzurechnen). Ergebnis bitgleich.
    #[inline(never)]
    pub fn build(&mut self, store: &MeshStore, list: &DrawList) {
        self.sprites.clear();
        self.sprites.extend_from_slice(&list.sprites);
        self.sprite_prims.clear();
        for i in 0..self.sprites.len() {
            let sp = self.sprites[i];
            if let Some(p) = self.sprite_prim(sp.pos, sp.size, self.tinted(gfx::from_color(sp.color))) {
                self.sprite_prims.push(p);
            }
        }
        let mut prims = core::mem::take(&mut self.prims);
        let mut rows = core::mem::take(&mut self.prim_rows);
        let mut verts = core::mem::take(&mut self.build_verts);
        prims.clear();
        rows.clear();
        let (w, h) = (self.w as i32, self.h as i32);
        let n = self.order.len();
        for (pass, mode) in [DrawMode::Opaque, DrawMode::Shadow, DrawMode::Blend50].into_iter().enumerate() {
            self.pass_start[pass] = prims.len();
            for j in 0..n {
                let e = self.order[if pass == 2 { n - 1 - j } else { j }];
                let it = &list.items[e.item as usize];
                if it.params.mode == mode {
                    self.emit_mesh(&mut verts, store.get(it.mesh), &it.model, &it.params, &mut |f| {
                        let passt = Prim::setup(w, h, f, &mut prims);
                        if let Some(p) = prims.get(rows.len()) {
                            rows.push(p.zeilen(h));
                        }
                        passt
                    });
                }
            }
        }
        self.pass_start[3] = prims.len();
        self.prim_rows = rows;
        self.fill_bins();
        self.prims = prims;
        self.build_verts = verts;
        self.built = self.frame;
    }

    /// Zeichnet das sortierte Bild in die Zeilen des Streifens `t`. Darf von
    /// mehreren Kernen gleichzeitig aufgerufen werden (je eigener Streifen und
    /// eigenes `s`). Nutzt die mit [`Renderer::build`] vorbereiteten Dreiecke;
    /// ohne sie wird jedes Objekt direkt in den Streifen gezeichnet.
    pub fn draw(&self, s: &mut Scratch, t: &mut Target, store: &MeshStore, list: &DrawList) {
        if s.frame != self.frame {
            s.frame = self.frame;
            s.stats = Stats::default();
        }
        if self.built != self.frame {
            return self.draw_direct(s, t, store, list);
        }
        self.draw_built(s, t);
    }

    /// Ist der aktuelle Frame mit [`Renderer::build`] aufbereitet?
    pub fn is_built(&self) -> bool {
        self.built == self.frame
    }

    /// Zeichnet die aufbereiteten Dreiecke und Partikel in den Streifen `t`
    /// (braucht weder Meshes noch Zeichenliste; nichts, wenn nicht
    /// aufbereitet).
    /// Ordnet die Dreiecke den Bändern zu (Zählen, Aufsummieren, Einsortieren
    /// – die Reihenfolge je Band bleibt die Zeichenreihenfolge).
    #[inline(never)]
    fn fill_bins(&mut self) {
        let bins = self.h.div_ceil(BIN_ROWS).max(1);
        let span = |&(y0, y1): &(i16, i16)| (y0 as usize / BIN_ROWS, (y1 as usize).saturating_sub(1) / BIN_ROWS);
        self.bin_start.clear();
        self.bin_start.resize(bins + 1, 0);
        for r in &self.prim_rows {
            let (b0, b1) = span(r);
            for b in b0..=b1.min(bins - 1) {
                self.bin_start[b + 1] += 1;
            }
        }
        for b in 0..bins {
            self.bin_start[b + 1] += self.bin_start[b];
        }
        self.bin_fill.clear();
        self.bin_fill.extend_from_slice(&self.bin_start[..bins]);
        self.bin_idx.clear();
        self.bin_idx.resize(self.bin_start[bins] as usize, 0);
        for (i, r) in self.prim_rows.iter().enumerate() {
            let (b0, b1) = span(r);
            for b in b0..=b1.min(bins - 1) {
                self.bin_idx[self.bin_fill[b] as usize] = i as u16;
                self.bin_fill[b] += 1;
            }
        }
    }

    #[inline(never)]
    pub fn draw_built(&self, s: &mut Scratch, t: &mut Target) {
        if s.frame != self.frame {
            s.frame = self.frame;
            s.stats = Stats::default();
        }
        if !self.is_built() {
            return;
        }
        let (y0, y1) = t.rows();
        s.band = (y0 as i32, y1 as i32);
        let band = s.band;
        let (rows0, px0) = (s.stats.rows, s.stats.px);
        let _count = Counted(&s.stats.rows as *const u32, rows0, &s.stats.px as *const u32, px0);
        // Liegt der Streifen in einem Band: nur dessen Dreiecke (gleiche
        // Reihenfolge, Partikel vor dem ersten Schatten-Dreieck wie unten).
        let (b0, b1) = (y0 / BIN_ROWS, y1.saturating_sub(1) / BIN_ROWS);
        if b0 == b1 && b0 + 1 < self.bin_start.len() {
            let list = &self.bin_idx[self.bin_start[b0] as usize..self.bin_start[b0 + 1] as usize];
            let mut sprites = false;
            for &i in list {
                let i = i as usize;
                if !sprites && i >= self.pass_start[1] {
                    sprites = true;
                    self.draw_sprite_prims(t, band);
                }
                let (py0, py1) = self.prim_rows[i];
                if (py1 as i32) <= band.0 || (py0 as i32) >= band.1 {
                    continue;
                }
                if self.prims[i].raster(t, band, &mut s.stats) {
                    s.stats.tris_drawn += 1;
                }
            }
            if !sprites {
                self.draw_sprite_prims(t, band);
            }
            return;
        }
        for pass in 0..3 {
            if pass == 1 {
                self.draw_sprite_prims(t, band);
            }
            let range = self.pass_start[pass]..self.pass_start[pass + 1];
            for (i, &(py0, py1)) in self.prim_rows[range.clone()].iter().enumerate() {
                if (py1 as i32) <= band.0 || (py0 as i32) >= band.1 {
                    continue;
                }
                if self.prims[range.start + i].raster(t, band, &mut s.stats) {
                    s.stats.tris_drawn += 1;
                }
            }
        }
    }

    /// Bisheriger Weg: jedes Objekt pro Streifen transformieren und zeichnen
    /// (Referenz für Tests, Rückfall ohne [`Renderer::build`]).
    pub fn draw_direct(&self, s: &mut Scratch, t: &mut Target, store: &MeshStore, list: &DrawList) {
        if s.frame != self.frame {
            s.frame = self.frame;
            s.stats = Stats::default();
        }
        let (y0, y1) = t.rows();
        s.band = (y0 as i32, y1 as i32);
        let n = self.order.len();
        for (pass, mode) in [DrawMode::Opaque, DrawMode::Shadow, DrawMode::Blend50].into_iter().enumerate() {
            if pass == 1 {
                for sp in &list.sprites {
                    self.draw_sprite(s, t, sp.pos, sp.size, self.tinted(gfx::from_color(sp.color)));
                }
            }
            for j in 0..n {
                let e = self.order[if pass == 2 { n - 1 - j } else { j }];
                if (e.y1 as i32) <= s.band.0 || (e.y0 as i32) >= s.band.1 {
                    continue;
                }
                let it = &list.items[e.item as usize];
                if it.params.mode == mode {
                    self.draw_mesh(s, t, store.get(it.mesh), &it.model, &it.params);
                }
            }
        }
    }

    /// Partikel einmal projizieren (gleiche Rundung wie [`Renderer::draw_sprite`]).
    fn sprite_prim(&self, pos: Vec3, size: f32, c: u16) -> Option<SpritePrim> {
        let v = Vec4::from_vec3(pos, 1.0);
        let w = self.rw.dot(v);
        if w < self.near || w > self.far {
            return None;
        }
        let iw = 1.0 / w;
        let sx = self.cx + self.rx.dot(v) * iw;
        let sy = self.cy + self.ry.dot(v) * iw;
        let r = (size * 0.5 * self.focal * iw).max(0.5);
        let z = ((self.near * iw * DEPTH_ONE) as i32 >> 8) as u16;
        let x0 = ceil_i32(sx - r - 0.5).max(0);
        let x1 = ceil_i32(sx + r - 0.5).min(self.w as i32);
        let y0 = ceil_i32(sy - r - 0.5).max(0);
        let y1 = ceil_i32(sy + r - 0.5).min(self.h as i32);
        (x0 < x1 && y0 < y1).then_some(SpritePrim { x0: x0 as i16, x1: x1 as i16, y0: y0 as i16, y1: y1 as i16, z, c })
    }

    /// Vorab projizierte Partikel in den Streifen zeichnen (nur die, die ihn berühren).
    fn draw_sprite_prims(&self, t: &mut Target, band: (i32, i32)) {
        for p in &self.sprite_prims {
            let (y0, y1) = ((p.y0 as i32).max(band.0), (p.y1 as i32).min(band.1));
            if y0 >= y1 {
                continue;
            }
            for y in y0..y1 {
                let o = (y as usize - t.row0) * t.w;
                let (a, b) = (o + p.x0 as usize, o + p.x1 as usize);
                for (d, c) in t.depth[a..b].iter_mut().zip(&mut t.color[a..b]) {
                    if p.z > *d {
                        *d = p.z;
                        *c = p.c;
                    }
                }
            }
        }
    }

    fn draw_sprite(&self, s: &Scratch, t: &mut Target, pos: Vec3, size: f32, c: u16) {
        let v = Vec4::from_vec3(pos, 1.0);
        let w = self.rw.dot(v);
        if w < self.near || w > self.far {
            return;
        }
        let iw = 1.0 / w;
        let sx = self.cx + self.rx.dot(v) * iw;
        let sy = self.cy + self.ry.dot(v) * iw;
        let r = (size * 0.5 * self.focal * iw).max(0.5);
        let z = ((self.near * iw * DEPTH_ONE) as i32 >> 8) as u16;
        let x0 = ceil_i32(sx - r - 0.5).max(0);
        let x1 = ceil_i32(sx + r - 0.5).min(t.w as i32);
        let y0 = ceil_i32(sy - r - 0.5).max(s.band.0);
        let y1 = ceil_i32(sy + r - 0.5).min(s.band.1);
        for y in y0..y1 {
            let o = (y as usize - t.row0) * t.w;
            for x in x0..x1 {
                let i = o + x as usize;
                if z > t.depth[i] {
                    t.depth[i] = z;
                    t.color[i] = c;
                }
            }
        }
    }

    /// Zeichnet ein Mesh (falls sichtbar) direkt in den Streifen.
    pub fn draw_mesh(&self, s: &mut Scratch, t: &mut Target, mesh: &Mesh, model: &Mat4, params: &DrawParams) {
        if mesh.positions.is_empty() {
            return;
        }
        s.stats.objects_drawn += 1;
        let mut verts = core::mem::take(&mut s.verts);
        let (w, h, mut prim) = (t.w as i32, t.h as i32, Vec::new());
        self.emit_mesh(&mut verts, mesh, model, params, &mut |f| {
            let passt = Prim::setup(w, h, f, &mut prim);
            if prim.pop().is_some_and(|p| p.raster(t, s.band, &mut Stats::default())) {
                s.stats.tris_drawn += 1;
            }
            passt
        });
        s.verts = verts;
    }

    /// Transformiert, clippt und beleuchtet ein Mesh; gibt jede sichtbare
    /// Fläche an `out`: Dreiecke und – wo zwei davon ein ebenes Viereck einer
    /// Farbe bilden (Würfelseiten) – Vierecke, mit halb so vielen Kanten und
    /// Zeilenstücken. Lehnt `out` ein Viereck ab (`false`), folgen seine
    /// Dreiecke einzeln.
    fn emit_mesh(
        &self,
        verts: &mut Vec<Vert>,
        mesh: &Mesh,
        model: &Mat4,
        params: &DrawParams,
        out: &mut impl FnMut(&Flaeche) -> bool,
    ) {
        let comb =
            |r: Vec4| Vec4::new(r.dot(model.cols[0]), r.dot(model.cols[1]), r.dot(model.cols[2]), r.dot(model.cols[3]));
        let (c0, c1, c2) = (model.cols[0].xyz(), model.cols[1].xyz(), model.cols[2].xyz());
        // Licht in den Modellraum holen (wie im PC-Renderer).
        let (mut lm, mut um) = (Vec3::ZERO, Vec3::ZERO);
        if !params.unlit {
            let (l0, l1, l2) = (c0.length().max(1e-12), c1.length().max(1e-12), c2.length().max(1e-12));
            let to_sun = -self.env.sun_dir;
            lm = Vec3::new(c0.dot(to_sun) / l0, c1.dot(to_sun) / l1, c2.dot(to_sun) / l2);
            um = Vec3::new(c0.y / l0, c1.y / l1, c2.y / l2);
        }
        let front_sign = if c0.cross(c1).dot(c2) < 0.0 { -1.0 } else { 1.0 };
        let lage = Lage { mx: comb(self.rx), my: comb(self.ry), mw: comb(self.rw), lm, um, front_sign };
        let teile = mesh.teile();
        let mut ab = (0, 0);
        for i in 0..teile.len().max(1) {
            let t = teile.get(i);
            let bis = t.map_or((mesh.positions.len(), mesh.tris.len()), |t| (t.ecken as usize, t.dreiecke as usize));
            let (ecken, dreiecke) = (ab.0..bis.0, ab.1..bis.1);
            ab = bis;
            // (ein ganzes Netz hat schon `sort` geprüft)
            if teile.len() > 1 && t.is_some_and(|t| self.frustum.aabb_neben(&t.aabb().transformed(model))) {
                continue;
            }
            let t0 = clock();
            self.project_verts(verts, &mesh.positions[ecken.clone()], &lage);
            let t1 = clock();
            BUILD_PROFILE[0].fetch_add(t1.wrapping_sub(t0), Relaxed);
            BUILD_PROFILE[2].fetch_add(dreiecke.len() as u32, Relaxed);
            BUILD_PROFILE[8].fetch_add(1, Relaxed);
            let _end = EndClock(t1);
            self.emit_tris(verts, mesh, ecken.start, dreiecke, &lage, params, out);
        }
    }

    /// Eckpunkte projizieren und einordnen (neben dem Bild, zu nah, …).
    #[inline(never)]
    fn project_verts(&self, verts: &mut Vec<Vert>, positions: &[Vec3], lage: &Lage) {
        let (cx, cy, near) = (self.cx, self.cy, self.near);
        let (mx, my, mw) = (lage.mx, lage.my, lage.mw);
        verts.clear();
        verts.extend(positions.iter().map(|p| {
            let v = Vec4::from_vec3(*p, 1.0);
            let (x, y, w) = (mx.dot(v), my.dot(v), mw.dot(v));
            let (rx, ry) = (cx * w, cy * w);
            let guard = (x.abs() > rx * GUARD) | (y.abs() > ry * GUARD);
            let f = (w < near) as u8 * F_NEAR
                | (x < -rx) as u8 * F_LEFT
                | (x > rx) as u8 * F_RIGHT
                | (y < -ry) as u8 * F_TOP
                | (y > ry) as u8 * F_BOTTOM
                | guard as u8 * F_GUARD;
            // (bei `F_NEAR` liest das niemand)
            let iw = 1.0 / w;
            Vert { x, y, w, sx: cx + x * iw, sy: cy + y * iw, z: near * iw, f }
        }));
    }

    /// Dreiecke `bereich` von `mesh`, deren Eckpunkte ab `basis` in `verts`
    /// stehen.
    #[inline(always)]
    fn emit_tris(
        &self,
        verts: &[Vert],
        mesh: &Mesh,
        basis: usize,
        bereich: core::ops::Range<usize>,
        lage: &Lage,
        params: &DrawParams,
        out: &mut impl FnMut(&Flaeche) -> bool,
    ) {
        let (cx, cy, near, mode) = (self.cx, self.cy, self.near, params.mode);
        let sv = |v: &Vert| Sv { x: v.sx, y: v.sy, z: v.z };
        let doppelt = |a: Sv, b: Sv, c: Sv| (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
        let mut naechstes = bereich.start;
        while naechstes < bereich.end {
            let ti = naechstes;
            naechstes += 1;
            let tri = mesh.tris[ti];
            let ecke = |i: u16| &verts[i as usize - basis];
            let (a, b, c) = (ecke(tri[0]), ecke(tri[1]), ecke(tri[2]));
            if a.f & b.f & c.f & REJECT != 0 {
                continue;
            }
            if (a.f | b.f | c.f) & CLIP == 0 {
                let (pa, pb, pc) = (sv(a), sv(b), sv(c));
                let flaeche = doppelt(pa, pb, pc);
                let front = flaeche * lage.front_sign < 0.0;
                if !front && !params.double_sided {
                    continue;
                }
                if let Some(&[a2, c2, d]) = mesh.tris[..bereich.end].get(naechstes)
                    && (a2, c2) == (tri[0], tri[2])
                    && mesh.colors[ti] == mesh.colors[naechstes]
                    && (params.unlit || mesh.normals[ti] == mesh.normals[naechstes])
                {
                    let d = ecke(d);
                    let pd = sv(d);
                    // Der Nebel gilt je Fläche: Reicht das Viereck weit in die
                    // Tiefe, behält jede Hälfte ihren.
                    let nebel = (b.w - d.w) * self.fog_inv;
                    // Nach aussen gewölbt: alle vier Ecken drehen gleich herum.
                    let (acd, abd) = (doppelt(pa, pc, pd), doppelt(pa, pb, pd));
                    let gleich = |x: f32| x * flaeche > 0.0;
                    if d.f & CLIP == 0 && nebel.abs() < 0.15 && gleich(acd) && gleich(abd) && gleich(flaeche + acd - abd) {
                        let col = self.shade(mesh, ti, lage, params, front, (a.w + b.w + c.w + d.w) * 0.25);
                        if out(&Flaeche { ecken: [pa, pb, pc, pd], viereck: true, flaeche, mode, col }) {
                            naechstes += 1;
                            continue;
                        }
                    }
                }
                let col = self.shade(mesh, ti, lage, params, front, (a.w + b.w + c.w) * (1.0 / 3.0));
                out(&Flaeche { ecken: [pa, pb, pc, pa], viereck: false, flaeche, mode, col });
            } else {
                let k0 = clock();
                let _clip = EndClip(k0);
                let (gx, gy) = (cx * GUARD, cy * GUARD);
                let planes: [ClipPlane; 5] =
                    [[0.0, 0.0, 1.0, -near], [1.0, 0.0, gx, 0.0], [-1.0, 0.0, gx, 0.0], [0.0, 1.0, gy, 0.0], [0.0, -1.0, gy, 0.0]];
                let mut poly = [ClipVertex::default(); MAX_CLIP_VERTS];
                let cv = |v: &Vert| ClipVertex { x: v.x, y: v.y, w: v.w };
                poly[0] = cv(a);
                poly[1] = cv(b);
                poly[2] = cv(c);
                let n = clip_polygon(&mut poly, 3, &planes);
                if n < 3 {
                    continue;
                }
                let mut sv = [Sv::default(); MAX_CLIP_VERTS];
                let mut area = 0.0;
                for k in 0..n {
                    let iw = 1.0 / poly[k].w;
                    sv[k] = Sv { x: cx + poly[k].x * iw, y: cy + poly[k].y * iw, z: near * iw };
                }
                for k in 0..n {
                    let (p, q) = (sv[k], sv[(k + 1) % n]);
                    area += p.x * q.y - q.x * p.y;
                }
                let front = area * lage.front_sign < 0.0;
                if !front && !params.double_sided {
                    continue;
                }
                let col = self.shade(mesh, ti, lage, params, front, (a.w + b.w + c.w).max(near) * (1.0 / 3.0));
                for k in 1..n - 1 {
                    let (a, b, c) = (sv[0], sv[k], sv[k + 1]);
                    out(&Flaeche { ecken: [a, b, c, a], viereck: false, flaeche: doppelt(a, b, c), mode, col });
                }
            }
        }
    }

    /// Flächenfarbe: Licht (oder eingebrannt), Tönung, Nebel pro Dreieck.
    #[allow(clippy::too_many_arguments)]
    #[inline]
    fn shade(&self, mesh: &Mesh, ti: usize, lage: &Lage, p: &DrawParams, front: bool, w: f32) -> u16 {
        // Schatten: halb mit (getöntem) Schwarz mischen – ohne Tönung genau
        // `darken` (avg(p, 0) == darken(p)).
        if p.mode == DrawMode::Shadow {
            return self.tinted(0);
        }
        let base = p.color_override.unwrap_or(mesh.colors[ti]);
        let env = &self.env;
        let mut c = if p.unlit {
            if p.tint == [1.0, 1.0, 1.0] { base } else { base.mul_rgb(p.tint) }
        } else {
            let n = if front { mesh.normals[ti] } else { -mesh.normals[ti] };
            let ndl = n.dot(lage.lm).max(0.0);
            let hemi = n.dot(lage.um) * 0.5 + 0.5;
            let mut l = [0.0f32; 3];
            for k in 0..3 {
                let amb = env.ambient_ground[k] + (env.ambient_sky[k] - env.ambient_ground[k]) * hemi;
                l[k] = (amb + env.sun_color[k] * ndl) * p.tint[k];
            }
            base.mul_rgb(l)
        };
        if self.fog_on && w > env.fog_start {
            // smoothstep mit vorab berechnetem Kehrwert (keine Division je Dreieck).
            let f = ((w - env.fog_start) * self.fog_inv).clamp(0.0, 1.0);
            c = c.lerp(self.fog_color, f * f * (3.0 - 2.0 * f));
        }
        self.tinted(gfx::from_color(c))
    }
}

/// Bucht beim Verlassen die in einem Streifen gefüllten Zeilen und Pixel auf
/// [`RENDER_PROFILE`] (Zeiger auf die Zähler in `Scratch`, Startwerte).
struct Counted(*const u32, u32, *const u32, u32);

impl Drop for Counted {
    fn drop(&mut self) {
        // SAFETY: Die Zeiger zeigen auf Felder des `Scratch`, der während des
        // ganzen Aufrufs lebt; nur gelesen, nachdem nicht mehr geschrieben wird.
        let (rows, px) = unsafe { (core::ptr::read_volatile(self.0), core::ptr::read_volatile(self.2)) };
        RENDER_PROFILE[3].fetch_add(rows.wrapping_sub(self.1), Relaxed);
        RENDER_PROFILE[4].fetch_add(px.wrapping_sub(self.3), Relaxed);
    }
}

/// Bucht beim Verlassen die Zeit seit `.0` auf die geclippten Dreiecke.
struct EndClip(u32);

impl Drop for EndClip {
    fn drop(&mut self) {
        BUILD_PROFILE[6].fetch_add(clock().wrapping_sub(self.0), Relaxed);
        BUILD_PROFILE[7].fetch_add(1, Relaxed);
    }
}

/// Bucht beim Verlassen die Zeit seit `.0` auf [`BUILD_PROFILE`] (Dreiecke).
struct EndClock(u32);

impl Drop for EndClock {
    fn drop(&mut self) {
        BUILD_PROFILE[1].fetch_add(clock().wrapping_sub(self.0), Relaxed);
    }
}

/// Schnelles `ceil` (ohne Bibliotheksaufruf). Gültig für |x| < 2^31.
#[inline(always)]
fn ceil_i32(x: f32) -> i32 {
    #[cfg(target_arch = "riscv32")]
    {
        let i: i32;
        // SAFETY: rechnet nur in Registern.
        unsafe { core::arch::asm!("fcvt.w.s {}, {}, rup", out(reg) i, in(freg) x, options(pure, nomem, nostack)) };
        i
    }
    #[cfg(not(target_arch = "riscv32"))]
    {
        let i = x as i32;
        if (i as f32) < x { i + 1 } else { i }
    }
}

/// Wie `x as i32`, ohne die drei Befehle, die dort aus NaN Null machen: Auch
/// ein sinnloses Ergebnis bleibt beim Rastern im Bild.
#[inline(always)]
fn ganz(x: f32) -> i32 {
    #[cfg(target_arch = "riscv32")]
    {
        let i: i32;
        // SAFETY: rechnet nur in Registern.
        unsafe { core::arch::asm!("fcvt.w.s {}, {}, rtz", out(reg) i, in(freg) x, options(pure, nomem, nostack)) };
        i
    }
    #[cfg(not(target_arch = "riscv32"))]
    {
        x as i32
    }
}

const FX: f32 = 65536.0;

/// Bis zu dieser Tiefe (1 = vorderste Ebene) rechnet `esp32os_decken`.
const NAH: f32 = 0.25;

/// Eine Fläche reicht bis an die Kamera: Bleibt wenigstens ihr Ausschnitt im
/// Bild (Spalten `x`, Zeilen `y` ab der Ecke mit Tiefe `z`) unter [`NAH`]?
#[cold]
#[inline(never)]
#[cfg_attr(target_os = "espidf", optimize(size))]
fn im_bild_fern(z: f32, x: [f32; 2], y: [f32; 2], dzdx: f32, dzdy: f32) -> bool {
    x.iter().all(|x| y.iter().all(|y| (z + dzdx * x + dzdy * y).abs() < DEPTH_ONE * NAH))
}

/// Zeilen je Band für die Zuordnung der Dreiecke zu Streifen (die
/// Firmware-Streifen sind 8 bzw. 16 Zeilen hoch und liegen in einem Band).
const BIN_ROWS: usize = 16;

/// Zahl als Bruch mit 16 Stellen, aus 1/256 (so rechnet die Tiefe). Der ganze
/// Teil getrennt: Er darf überlaufen wie beim Weiterzählen auch.
#[inline(always)]
fn tiefe_fx(v: f32) -> u32 {
    let i = ganz(v);
    ((i as u32) << 8).wrapping_add(ganz((v - i as f32) * 256.0) as u32)
}

/// Sichtbare Fläche im Bild: Viereck (konvex, Ecken der Reihe nach) oder
/// Dreieck (die vierte Ecke ist dann die erste).
struct Flaeche {
    ecken: [Sv; 4],
    viereck: bool,
    /// Doppelte Fläche der ersten drei Ecken, mit Vorzeichen.
    flaeche: f32,
    mode: DrawMode,
    col: u16,
}

/// Gerade Kante: Spalte in ihrer ersten Zeile und Schritt je Zeile (16.16).
#[derive(Clone, Copy, Debug, Default)]
#[repr(C)]
struct Kante {
    x: i32,
    d: i32,
}

/// Ein für das Rastern vorbereitetes Dreieck oder Viereck (einmal pro Frame,
/// gilt für alle Streifen): links und rechts je höchstens zwei Kanten
/// untereinander, dazu die Ebene der Tiefe. Höchstens eine Zeile des ersten
/// Caches: Jeder Streifen holt es sich mit einem Zugriff. (Reihenfolge bis
/// `col` wie in glas.c.)
#[derive(Clone, Copy, Debug)]
#[repr(C, align(64))]
struct Prim {
    /// Erste Zeile (ungeclippt), Beginn der unteren Kante links und rechts,
    /// Ende.
    y: [i16; 4],
    links: [Kante; 2],
    rechts: [Kante; 2],
    /// Tiefe (16.16, siehe [`span`]) in Spalte 0 der ersten Zeile und ihre
    /// Schritte. Rechnet modulo 2^32: Nur im Prim selbst muss sie passen.
    z: u32,
    dzdx: u32,
    dzdy: u32,
    col: u16,
    mode: DrawMode,
    /// Tiefe überall klein und flach genug für `esp32os_decken`.
    flach: bool,
}
const _: () = assert!(size_of::<Prim>() == 64);

impl Prim {
    /// Zeilen `[y0, y1)` im Bild aus `h` Zeilen (für den schnellen Streifentest).
    fn zeilen(&self, h: i32) -> (i16, i16) {
        (self.y[0].max(0), self.y[3].min(h as i16))
    }

    /// Bereitet `f` für ein `w` × `h` grosses Bild vor und legt es in `aus` ab,
    /// ausser es bedeckt keinen Punkt. `false`: Das Viereck hat auf einer Seite
    /// drei Kanten oder ist nicht eben.
    fn setup(w: i32, h: i32, f: &Flaeche, aus: &mut Vec<Prim>) -> bool {
        // Bezogen auf die Mitte der Punkte, Spalten gleich in 16.16; dazu die
        // erste Zeile unter jeder Ecke
        let v = f.ecken.map(|e| Sv { x: (e.x - 0.5) * FX, y: e.y - 0.5, z: e.z });
        let zeile = v.map(|v| ceil_i32(v.y));
        let (mut oben, mut unten) = (0, 0);
        for i in 1..4 {
            if v[i].y < v[oben].y {
                oben = i;
            }
            if v[i].y > v[unten].y {
                unten = i;
            }
        }
        let (y_top, y_bot) = (zeile[oben], zeile[unten]);
        if y_top.max(0) >= y_bot.min(h) || f.flaeche.is_nan() || f.flaeche.abs() < 1e-6 {
            return true;
        }
        let spalte = |x: f32| ganz(x).wrapping_add(0xFFFF) >> 16;
        let x_min = v[0].x.min(v[1].x).min(v[2].x).min(v[3].x);
        let x_max = v[0].x.max(v[1].x).max(v[2].x).max(v[3].x);
        if spalte(x_min).max(0) >= spalte(x_max).min(w) {
            return true;
        }
        // Ebene der Tiefe durch die ersten drei Ecken
        let d = |i: usize| Sv { x: v[i].x - v[0].x, y: v[i].y - v[0].y, z: v[i].z - v[0].z };
        let (d1, d2) = (d(1), d(2));
        let k = DEPTH_ONE / f.flaeche;
        let dzdx = (d1.z * d2.y - d2.z * d1.y) * k;
        let dzdy = (d2.z * d1.x - d1.z * d2.x) * (k / FX);
        // (je 1/65536 Spalte, passend zu `v`)
        let dzdx_fein = dzdx / FX;
        if f.viereck {
            // (auf eine Stufe des Tiefenpuffers genau)
            let d3 = d(3);
            let ab = d3.z * DEPTH_ONE - dzdx_fein * d3.x - dzdy * d3.y;
            if ab.is_nan() || ab.abs() >= 256.0 {
                return false;
            }
        }
        // Von der obersten Ecke in beiden Richtungen zur untersten; Kanten
        // ohne eigene Zeile fallen weg
        let mut seiten = [([Kante::default(); 2], y_bot); 2];
        for (seite, (kanten, mitte)) in seiten.iter_mut().enumerate() {
            let (mut n, mut i) = (0, oben);
            while i != unten {
                let j = (i + 1 + 2 * seite) & 3;
                if zeile[i] < zeile[j] {
                    if n == 2 {
                        return false;
                    }
                    if n == 1 {
                        *mitte = zeile[i];
                    }
                    let steigung = (v[j].x - v[i].x) / (v[j].y - v[i].y);
                    kanten[n] = Kante { x: ganz(v[i].x + steigung * (zeile[i] as f32 - v[i].y)), d: ganz(steigung) };
                    n += 1;
                }
                i = j;
            }
        }
        // (im Uhrzeigersinn läuft die erste Seite rechts hinunter)
        if f.flaeche > 0.0 {
            seiten.swap(0, 1);
        }
        let [(links, yl), (rechts, yr)] = seiten;
        // Tiefe unter 2^30, dazu je acht Schritte unter 2^26: bleibt unter 2^31.
        let flach = dzdx.abs() < (1 << 18) as f32
            && (v.iter().all(|v| v.z < NAH) || {
                let x = [x_min.max(0.0), x_max.min(w as f32 * FX)].map(|x| x - v[0].x);
                let y = [y_top.max(0), y_bot.min(h)].map(|y| y as f32 - v[0].y);
                im_bild_fern(v[0].z * DEPTH_ONE, x, y, dzdx_fein, dzdy)
            });
        aus.push(Prim {
            y: [y_top, yl, yr, y_bot].map(|y| y as i16),
            links,
            rechts,
            z: tiefe_fx(v[0].z * DEPTH_ONE - dzdx_fein * v[0].x + dzdy * (y_top as f32 - v[0].y)),
            dzdx: tiefe_fx(dzdx),
            dzdy: tiefe_fx(dzdy),
            col: f.col,
            mode: f.mode,
            flach,
        });
        true
    }

    /// Rastert die Zeilen `band` (innerhalb der Zeilen von `t`). `false`: keine
    /// davon.
    #[inline]
    fn raster(&self, t: &mut Target, band: (i32, i32), st: &mut Stats) -> bool {
        let (y, ende) = (band.0.max(self.y[0] as i32), band.1.min(self.y[3] as i32));
        if y >= ende {
            return false;
        }
        let (w, row0) = (t.w, t.row0);
        // Alle Zeilen liegen im Streifen: y ∈ [y, ende) ⊆ Zeilen von `t`.
        assert!(y as usize >= row0 && (ende as usize - row0) * w <= t.color.len() && (ende as usize - row0) * w <= t.depth.len());
        let o = (y as usize - row0) * w;
        let (zp, cp) = (t.depth.as_mut_ptr().wrapping_add(o), t.color.as_mut_ptr().wrapping_add(o));
        #[cfg(target_os = "espidf")]
        if self.flach && VEKTOR.load(Relaxed) && (zp as usize | cp as usize | 2 * w) & 15 == 0 {
            let mut gezeichnet = [0; 2];
            // SAFETY: Zeilen im Streifen (assert oben), ausgerichtet und aus
            // ganzen Gruppen zu acht.
            unsafe { esp32os_decken(zp, cp, core::ptr::from_ref(self).cast(), w as i32, y, ende, &mut gezeichnet, self.mode != DrawMode::Opaque) };
            st.rows += gezeichnet[0];
            st.px += gezeichnet[1];
            return true;
        }
        // SAFETY: Zeilen im Streifen (assert oben).
        unsafe { self.malen(zp, cp, w, (y, ende), st) };
        true
    }

    /// Zeichnet die Zeilen `y..ende` ab `zp` (Tiefe) und `cp` (Farbe). (Eigene
    /// Funktion, damit `raster` am Board nicht für sie Register sichert.)
    ///
    /// # Safety
    /// Beide Zeiger müssen für diese Zeilen zu `w` Punkten gültig sein.
    #[inline(never)]
    unsafe fn malen(&self, zp: *mut u16, cp: *mut u16, w: usize, zeilen: (i32, i32), st: &mut Stats) {
        // SAFETY: gibt der Aufrufer weiter.
        unsafe {
            match self.mode {
                DrawMode::Opaque => self.malen_als::<false>(zp, cp, w, zeilen, st),
                // Schatten = halb mit (getöntem) Schwarz mischen, siehe `shade`.
                DrawMode::Shadow | DrawMode::Blend50 => self.malen_als::<true>(zp, cp, w, zeilen, st),
            }
        }
    }

    /// [`Prim::malen`] – die Art steht so schon beim Übersetzen fest.
    #[inline(always)]
    unsafe fn malen_als<const HALB: bool>(&self, mut zp: *mut u16, mut cp: *mut u16, w: usize, (y, ende): (i32, i32), st: &mut Stats) {
        let [y_top, yl, yr, _] = self.y.map(i32::from);
        // Kanten in Zeile `y`: die obere oder schon die untere
        let ab = |k: &[Kante; 2], mitte: i32| {
            let (k, von) = if y < mitte { (k[0], y_top) } else { (k[1], mitte) };
            Kante { x: k.x.wrapping_add((y - von).wrapping_mul(k.d)), d: k.d }
        };
        let (mut l, mut r) = (ab(&self.links, yl), ab(&self.rechts, yr));
        let mut z = self.z.wrapping_add(((y - y_top) as u32).wrapping_mul(self.dzdy));
        for y in y..ende {
            if y == yl {
                l = self.links[1];
            }
            if y == yr {
                r = self.rechts[1];
            }
            let x0 = (l.x.wrapping_add(0xFFFF) >> 16).max(0);
            let x1 = (r.x.wrapping_add(0xFFFF) >> 16).min(w as i32);
            if x0 < x1 {
                let (x0, n) = (x0 as usize, (x1 - x0) as usize);
                st.rows += 1;
                st.px += n as u32;
                let zz = z.wrapping_add((x0 as u32).wrapping_mul(self.dzdx));
                // SAFETY: 0 ≤ x0 < x1 ≤ w.
                unsafe { span::<HALB>(cp.add(x0), zp.add(x0), n, zz, self.dzdx, self.col) };
            }
            l.x = l.x.wrapping_add(l.d);
            r.x = r.x.wrapping_add(r.d);
            z = z.wrapping_add(self.dzdy);
            (cp, zp) = (cp.wrapping_add(w), zp.wrapping_add(w));
        }
    }
}

#[cfg(target_os = "espidf")]
unsafe extern "C" {
    /// Wie [`Prim::malen`], acht Punkte auf einmal
    /// (firmware/komponenten/esp32os/glas.c). `p` zeigt auf ein [`Prim`]; C
    /// liest es nur bis `col`.
    fn esp32os_decken(z: *mut u16, c: *mut u16, p: *const core::ffi::c_void, breite: i32, y: i32, ende: i32, gezeichnet: &mut [u32; 2], halb: bool);
}

/// Darf der Renderer `esp32os_decken` benutzen?
static VEKTOR: AtomicBool = AtomicBool::new(false);

/// Beim Start: Zeichnen die Vektorbefehle Punkt für Punkt dasselbe, benutzt der
/// Renderer sie ab jetzt. `false`: Sie rechnen anders und bleiben aus.
#[cfg_attr(target_os = "espidf", optimize(size))]
pub fn vektor_einsetzen() -> bool {
    const W: usize = 48;
    const H: usize = 8;
    #[derive(Clone, Copy, PartialEq)]
    #[repr(align(16))]
    struct Feld([u16; W * H]);
    let mut x = 0x1357_9BDFu32;
    let mut zahl = |bis: u32| {
        x = x.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        (x >> 8) % bis
    };
    let mut felder = [[Feld([0; W * H]); 2]; 2];
    let mut prim = Vec::new();
    let mut gleich = true;
    for runde in 0..240 {
        // Alle acht Runden ein neuer Hintergrund; jedes Dreieck kommt zweimal
        // (gleiche Tiefe, andere Farbe und Art).
        if runde % 8 == 0 {
            for i in 0..W * H {
                let (z, c) = (zahl(0x4000) as u16, zahl(0x1_0000) as u16);
                for f in &mut felder {
                    (f[0].0[i], f[1].0[i]) = (z, c);
                }
            }
        }
        if runde % 2 == 0 {
            let mut ecke = || Sv { x: zahl(96) as f32 - 24.0, y: zahl(80) as f32 * 0.25 - 6.0, z: zahl(0x4000) as f32 / 65536.0 };
            let [a, b, c] = [ecke(), ecke(), ecke()];
            let flaeche = (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
            let f = Flaeche { ecken: [a, b, c, a], viereck: false, flaeche, mode: DrawMode::Opaque, col: 0 };
            prim.clear();
            Prim::setup(W as i32, H as i32, &f, &mut prim);
        }
        let Some(p) = prim.first_mut() else { continue };
        p.mode = if zahl(3) == 0 { DrawMode::Blend50 } else { DrawMode::Opaque };
        p.col = zahl(0x1_0000) as u16;
        let mut zaehler = [(0, 0); 2];
        for (an, f) in felder.iter_mut().enumerate() {
            VEKTOR.store(an == 1, Relaxed);
            let [z, c] = f;
            let mut st = Stats::default();
            p.raster(&mut Target::new(&mut c.0, &mut z.0, W, H), (0, H as i32), &mut st);
            zaehler[an] = (st.rows, st.px);
        }
        gleich &= felder[0] == felder[1] && zaehler[0] == zaehler[1];
    }
    VEKTOR.store(gleich, Relaxed);
    gleich
}

/// Ein Zeilenstück aus `n` Pixeln ab `cp`/`zp`: Tiefe `zz` (16.16, steigt je
/// Pixel um `dz`) gegen den Tiefenpuffer prüfen, dann Farbe und
/// Tiefe schreiben oder die Farbe zur `HALB` mischen.
///
/// # Safety
/// `cp` und `zp` müssen für `n` Pixel gültig sein.
#[inline(always)]
#[allow(unused_assignments)]
unsafe fn span<const HALB: bool>(cp: *mut u16, zp: *mut u16, n: usize, mut zz: u32, dz: u32, col: u16) {
    let mut i = 0;
    macro_rules! px {
        ($k:expr) => {{
            let d = (zz >> 16) as u16;
            let (c, z) = (cp.add(i + $k), zp.add(i + $k));
            if d > *z {
                if HALB {
                    *c = gfx::avg(*c, col);
                } else {
                    *z = d;
                    *c = col;
                }
            }
            zz = zz.wrapping_add(dz);
        }};
    }
    // SAFETY (alle Zugriffe): i + k < n.
    unsafe {
        while i + 4 <= n {
            px!(0);
            px!(1);
            px!(2);
            px!(3);
            i += 4;
        }
        while i < n {
            px!(0);
            i += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;
    use spatz::render::shapes;

    fn target<'a>(c: &'a mut [u16], d: &'a mut [u16]) -> Target<'a> {
        Target::new(c, d, gfx::W, gfx::H)
    }

    fn scene() -> (MeshStore, DrawList, Camera, Environment) {
        let mut store = MeshStore::new();
        let cube = store.add(shapes::box_centered(Vec3::splat(2.0), Color::hex(0xFF4080)));
        let mut list = DrawList::new();
        for i in 0..5 {
            list.add(cube, Mat4::translation(Vec3::new(i as f32 * 2.5 - 5.0, 0.0, -6.0 - i as f32)));
        }
        let mut cam = Camera { fov_y: 1.0, near: 0.1, far: 80.0, ..Camera::default() };
        cam.look_at(Vec3::new(0.0, 2.0, 4.0), Vec3::new(0.0, 0.0, -6.0));
        (store, list, cam, Environment { fog: true, fog_start: 8.0, fog_end: 30.0, ..Environment::default() })
    }

    /// Opake Zeilenstücke (entrollte Schleife, 16.16-Tiefe) ergeben dasselbe
    /// wie die einfache Rechnung Pixel für Pixel – bei jeder Ausrichtung,
    /// Länge und vorhandenen Tiefe.
    #[test]
    fn opaque_span_matches_per_pixel() {
        let mut seed = 12345u32;
        let mut rnd = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            seed
        };
        for n in 0..24usize {
            for off in 0..2usize {
                for _ in 0..20 {
                    // u32-Speicher → u16-Sicht garantiert 4-Byte-ausgerichtet.
                    let mut cw = vec![0u32; 16];
                    let mut zw = vec![0u32; 16];
                    for (c, z) in cw.iter_mut().zip(zw.iter_mut()) {
                        *c = rnd();
                        *z = rnd() & 0x7FFF_7FFF;
                    }
                    let zz = rnd() & 0x7FFF_FFFF;
                    let dz = (rnd() % 0x4_0000).wrapping_sub(0x2_0000);
                    let col = rnd() as u16;
                    // Referenz: Pixel für Pixel.
                    let (c0, z0): (Vec<u16>, Vec<u16>) = unsafe {
                        (
                            core::slice::from_raw_parts(cw.as_ptr() as *const u16, 32).to_vec(),
                            core::slice::from_raw_parts(zw.as_ptr() as *const u16, 32).to_vec(),
                        )
                    };
                    let (mut cr, mut zr) = (c0.clone(), z0.clone());
                    let mut z = zz;
                    for k in 0..n {
                        let d = (z >> 16) as u16;
                        if d > zr[off + k] {
                            zr[off + k] = d;
                            cr[off + k] = col;
                        }
                        z = z.wrapping_add(dz);
                    }
                    unsafe {
                        let cp = (cw.as_mut_ptr() as *mut u16).add(off);
                        let zp = (zw.as_mut_ptr() as *mut u16).add(off);
                        span::<false>(cp, zp, n, zz, dz, col);
                        let c1 = core::slice::from_raw_parts(cw.as_ptr() as *const u16, 32);
                        let z1 = core::slice::from_raw_parts(zw.as_ptr() as *const u16, 32);
                        assert_eq!(c1, &cr[..], "Farbe n={n} off={off}");
                        assert_eq!(z1, &zr[..], "Tiefe n={n} off={off}");
                    }
                }
            }
        }
    }

    /// Die Startprüfung der Vektorbefehle hält der einfache Weg selbst aus.
    #[test]
    fn startpruefung_geht_auf() {
        assert!(vektor_einsetzen());
    }

    /// Ein Viereck bedeckt dieselben Punkte mit derselben Tiefe wie seine zwei
    /// Dreiecke; unebene lehnt `setup` ab.
    #[test]
    fn viereck_wie_zwei_dreiecke() {
        let mut seed = 7u32;
        let mut zahl = |bis: u32| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            ((seed >> 8) % bis) as f32
        };
        let mut gezeichnet = 0;
        for _ in 0..400 {
            // Parallelogramm in einer Ebene: konvex, Umlauf beliebig
            let (a, u, v) = (
                Sv { x: zahl(300) - 20.0, y: zahl(200) - 20.0, z: 0.2 },
                Sv { x: zahl(120) - 60.0, y: zahl(120) - 60.0, z: zahl(100) * 1e-4 },
                Sv { x: zahl(120) - 60.0, y: zahl(120) - 60.0, z: zahl(100) * 1e-4 },
            );
            let plus = |a: Sv, b: Sv| Sv { x: a.x + b.x, y: a.y + b.y, z: a.z + b.z };
            let e = [a, plus(a, u), plus(plus(a, u), v), plus(a, v)];
            let flaeche = u.x * v.y - u.y * v.x;
            let bild = |stuecke: &[Flaeche]| {
                let (mut c, mut d) = (vec![0u16; gfx::W * gfx::H], vec![0u16; gfx::W * gfx::H]);
                let mut p = Vec::new();
                assert!(stuecke.iter().all(|f| Prim::setup(gfx::W as i32, gfx::H as i32, f, &mut p)));
                let mut t = target(&mut c, &mut d);
                for p in &p {
                    p.raster(&mut t, (0, gfx::H as i32), &mut Stats::default());
                }
                (c, d)
            };
            let f = |ecken, viereck| Flaeche { ecken, viereck, flaeche, mode: DrawMode::Opaque, col: 0xFFFF };
            let ganz = bild(&[f(e, true)]);
            let halb = bild(&[f([e[0], e[1], e[2], e[0]], false), f([e[0], e[2], e[3], e[0]], false)]);
            assert!(ganz.0 == halb.0, "gleiche Punkte: {e:?}");
            assert!(ganz.1.iter().zip(&halb.1).all(|(a, b)| a.abs_diff(*b) <= 1), "gleiche Tiefe: {e:?}");
            gezeichnet += ganz.0.iter().filter(|&&c| c != 0).count();
            if flaeche.abs() > 100.0 {
                let mut schief = e;
                schief[3].z += 0.01;
                assert!(!Prim::setup(gfx::W as i32, gfx::H as i32, &f(schief, true), &mut Vec::new()) || ganz.0.iter().all(|&c| c == 0));
            }
        }
        assert!(gezeichnet > 100_000, "{gezeichnet}");
    }

    #[test]
    fn ordnen_wie_die_bibliothek() {
        let mut seed = 3u32;
        for n in (0..40).chain([135, 700]) {
            let mut v: Vec<Entry> = (0..n)
                .map(|item| {
                    seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    // (oft gleich tief, auch hinter der Kamera)
                    Entry { depth: (seed >> 26) as f32 * 0.5 - 4.0, item, y0: 0, y1: 1 }
                })
                .collect();
            let mut soll = v.clone();
            soll.sort_by(|a, b| a.depth.total_cmp(&b.depth));
            ordnen(&mut v);
            assert!(v.iter().map(|e| e.item).eq(soll.iter().map(|e| e.item)), "{n}");
        }
    }

    /// Zwei Streifen – nacheinander oder auf zwei Threads gleichzeitig –
    /// ergeben exakt dasselbe Bild wie ein Durchgang.
    #[test]
    fn strips_equal_full_frame() {
        let (store, list, cam, env) = scene();
        let n = gfx::W * gfx::H;
        let (mut c1, mut d1) = (vec![0u16; n], vec![0u16; n]);
        let mut r = Renderer::new(16);
        r.begin(&cam, &env, gfx::W, gfx::H);
        r.sort(&store, &list);
        let mut s1 = Scratch::with_capacity(64);
        let mut t1 = target(&mut c1, &mut d1);
        r.clear(&mut t1);
        r.draw(&mut s1, &mut t1, &store, &list);
        assert!(s1.stats.tris_drawn > 10);

        // Nacheinander in zwei Streifen.
        let (mut c2, mut d2) = (vec![0u16; n], vec![0u16; n]);
        let (mut top, mut bottom) = target(&mut c2, &mut d2).split(77);
        let mut s2 = Scratch::default();
        for t in [&mut top, &mut bottom] {
            r.clear(t);
            r.draw(&mut s2, t, &store, &list);
        }
        assert_eq!(c1, c2);

        // Zwei Threads gleichzeitig (wie die beiden Kerne des ESP32-P4).
        let (mut c3, mut d3) = (vec![0u16; n], vec![0u16; n]);
        let (mut top, mut bottom) = target(&mut c3, &mut d3).split(gfx::H / 2);
        let (store, list, r) = (&store, &list, &r);
        std::thread::scope(|sc| {
            sc.spawn(move || {
                let mut s = Scratch::default();
                r.clear(&mut bottom);
                r.draw(&mut s, &mut bottom, store, list);
            });
            let mut s = Scratch::default();
            r.clear(&mut top);
            r.draw(&mut s, &mut top, store, list);
        });
        assert_eq!(c1, c3);
        let sky = c1[0];
        assert!(c1.iter().filter(|&&p| p != sky).count() > 1000, "Würfel sichtbar");
    }

    /// Keine Lücken: zwei Dreiecke eines Quadrats decken jedes Pixel genau einmal.
    #[test]
    fn shared_edges_have_no_gaps() {
        let (mut c, mut d) = (vec![0u16; gfx::W * gfx::H], vec![0u16; gfx::W * gfx::H]);
        let mut t = target(&mut c, &mut d);
        let p = |x, y| Sv { x, y, z: 0.5 };
        let (a, b, cc, dd) = (p(10.3, 10.7), p(200.1, 15.2), p(190.6, 140.9), p(20.2, 130.4));
        let band = (0, gfx::H as i32);
        for [a, b, c] in [[a, b, cc], [a, cc, dd]] {
            let flaeche = (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
            let f = Flaeche { ecken: [a, b, c, a], viereck: false, flaeche, mode: DrawMode::Blend50, col: gfx::rgb(255, 255, 255) };
            let mut p = Vec::new();
            assert!(Prim::setup(gfx::W as i32, gfx::H as i32, &f, &mut p));
            assert!(p[0].raster(&mut t, band, &mut Stats::default()));
        }
        // Doppelt gezeichnet → heller als eine Mischung mit Schwarz.
        let once = gfx::avg(0, gfx::rgb(255, 255, 255));
        assert!(c.iter().all(|&px| px == 0 || px == once));
        assert!(c.iter().filter(|&&px| px == once).count() > 15000);
    }
}
