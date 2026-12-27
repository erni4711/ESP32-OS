//! Laufzeit-Welt: aus der Level-Beschreibung erzeugte Objekte, ihre
//! Bewegung pro Simulationsschritt und ihr Zeichnen.

use crate::assets::{self, Assets};
use crate::level::{Def, GoalStyle, LevelDef, RouteStep, Theme};
use alloc::string::String;
use alloc::vec::Vec;
use spatz::anim::Spring;
use spatz::math::{TAU, Vec2, abs, atan2, cos, sin, sqrt};
use spatz::physics::{Collider, CollisionWorld, Shape};
use spatz::prelude::*;

pub const TAG_STATIC: u32 = 0;
pub const TAG_MALLOW: u32 = 1;
pub const TAG_FRIDGE: u32 = 2;
pub const TAG_MOVING: u32 = 3;
/// Feste, glatte Plattform (Eis): kaum Haftung.
pub const TAG_SLIPPERY: u32 = 4;
/// So lange trägt brüchiges Eis, bevor es wegbricht (s).
pub const CRUMBLE_DELAY: f32 = 0.7;
/// So lange bleibt es weg (s).
pub const CRUMBLE_BACK: f32 = 3.5;

/// Herdplatte: glüht im Takt (heiss in der ersten Hälfte jeder Periode).
#[derive(Clone, Copy, Debug)]
pub struct Heat {
    pub period: f32,
    pub phase: f32,
    /// Glühende Variante des Meshes.
    pub hot_mesh: MeshId,
}

impl Heat {
    pub fn hot(&self, t: f32) -> bool {
        let x = t / self.period + self.phase;
        x - spatz::math::floor(x) < 0.5
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Motion {
    pub delta: Vec3,
    pub period: f32,
    pub phase: f32,
}

impl Motion {
    /// Bewegungsanteil 0..1 (weich hin und her).
    pub fn fraction(&self, t: f32) -> f32 {
        0.5 - 0.5 * cos(TAU * (t / self.period + self.phase))
    }
}

/// Ab dieser Blicktiefe werden Kleinteile (Streusel, Tropfen, Deko) weggelassen.
/// (ESP32-P4: früheres Nebelende als am PC → kürzer, aber deutlich weiter als
/// auf dem alten ESP32.)
pub const DETAIL_LOD: f32 = 22.0;
pub const SMALL_LOD: f32 = 56.0;
/// Ab hier werden Kirschen als einfache Oktaeder gezeichnet.
pub const CHERRY_LOD: f32 = 14.0;

pub struct Platform {
    pub mesh: MeshId,
    /// Optionales Detail-Mesh (nur aus der Nähe gezeichnet).
    pub detail: Option<MeshId>,
    pub collider: usize,
    pub origin: Vec3,
    /// Umkreis um den Ursprung (unbekannt: unendlich).
    pub umkreis: f32,
    pub motion: Option<Motion>,
    pub offset: Vec3,
    pub prev_offset: Vec3,
    /// Nachfedern nach einer Landung (rein optisch): < 0 = gestaucht.
    pub wobble: Spring,
    /// Weichheit (Kuchen weich, Kekse/Schokolade härter, grosse Teile träger).
    pub softness: f32,
    /// Herdplatte.
    pub heat: Option<Heat>,
    /// Brüchiges Eis: Zeit seit dem Betreten (< 0 = unberührt).
    pub crumble: Option<f32>,
}

impl Platform {
    /// Eigenfrequenz des Nachfederns (härtere Plattformen schwingen schneller).
    fn wobble_omega(&self) -> f32 {
        (2.6 + 2.0 * (1.0 - self.softness)) * TAU
    }

    /// Lässt die Plattform nach einer Landung nachfedern.
    pub fn land(&mut self, speed: f32) {
        self.wobble.kick(-(speed * 0.085 * self.softness).min(1.8));
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemKind {
    Cherry,
    Ice,
    /// Warmer Kakao (gegen Frost im Gefrierfach).
    Cocoa,
}

pub struct Item {
    pub kind: ItemKind,
    pub pos: Vec3,
    pub taken: bool,
    /// Zeit seit dem Einsammeln (Animation).
    pub pop: f32,
    pub phase: f32,
}

pub struct Donut {
    pub start: Vec3,
    pub delta: Vec2,
    pub speed: f32,
    pub s: f32,
    pub dir: f32,
    pub hop: f32,
    pub pos: Vec3,
    pub prev_pos: Vec3,
    pub facing: f32,
    pub prev_facing: f32,
    pub alive: bool,
    /// > 0: wird gerade plattgemacht (Sekunden seit dem Treffer).
    pub squash: f32,
    /// Teig-Wabbeln nach jedem Hüpfer (rein optisch).
    pub jiggle: Spring,
}

pub struct Mallow {
    pub pos: Vec3,
    pub collider: usize,
    pub squash: f32,
    pub squash_vel: f32,
    /// Seitliches Ovalschwingen nach dem Abprallen (rein optisch).
    pub oval: Spring,
}

pub struct Spinner {
    pub pos: Vec3,
    pub length: f32,
    pub speed: f32,
    pub angle: f32,
    pub prev_angle: f32,
    pub bar: MeshId,
}

impl Spinner {
    /// Höhe des Balkens über dem Boden.
    pub const BAR_Y: f32 = 0.5;
    pub const BAR_R: f32 = 0.17;

    /// Endpunkte des Balkens (XZ).
    pub fn segment(&self) -> (Vec2, Vec2) {
        let d = Vec2::new(cos(self.angle), -sin(self.angle)) * (self.length * 0.5);
        let c = self.pos.xz();
        (c - d, c + d)
    }
}

pub struct Checkpoint {
    pub pos: Vec3,
    pub active: bool,
    pub wobble: f32,
    /// Auf „Schwer“ ist nur ein Teil der Checkpoints vorhanden.
    pub enabled: bool,
}

pub struct Fridge {
    pub pos: Vec3,
    pub yaw: f32,
    pub style: GoalStyle,
    pub door: f32,
    pub prev_door: f32,
}

impl Fridge {
    /// Punkt vor der Tür, an dem das Ziel ausgelöst wird.
    pub fn goal_point(&self) -> Vec3 {
        self.pos + Quat::from_rotation_y(self.yaw).rotate(Vec3::new(0.0, 0.0, 1.6))
    }
}

/// Wo die Kamera steht und wie weit sie sieht: Was dahinter oder zu weit weg
/// liegt (meist mehr als die Hälfte eines Levels), kommt gar nicht erst in die
/// Zeichenliste. Der Renderer verwürfe es beim Sortieren ohnehin.
pub struct Sicht {
    pub von: Vec3,
    pub blick: Vec3,
    pub weit: f32,
}

impl Sicht {
    /// Kann etwas im Umkreis `r` um `p` zu sehen sein, das höchstens bis zur
    /// Blicktiefe `weit` gezeichnet wird?
    #[inline(never)]
    fn nah(&self, p: Vec3, r: f32, weit: f32) -> bool {
        let d = (p - self.von).dot(self.blick);
        d > -r && d < self.weit.min(weit) + r
    }
}

/// Umkreis von Kirsche, Eis, Kakao und Donut samt Bewegung.
const KLEIN: f32 = 4.0;

pub struct Deco {
    pub mesh: MeshId,
    pub model: Mat4,
    /// Umkreis um den Ursprung (unbekannt: unendlich).
    pub umkreis: f32,
    /// Mesh gehört nur dieser Deko → Licht kann eingebrannt werden.
    pub unique: bool,
    pub baked: bool,
}

pub struct Cloud {
    pub base: Vec3,
    pub scale: f32,
    pub phase: f32,
}

pub struct Hint {
    pub pos: Vec3,
    pub r: f32,
    pub text: String,
}

pub struct World {
    pub collision: CollisionWorld,
    pub platforms: Vec<Platform>,
    /// Indizes der bewegten Plattformen (in Level-Reihenfolge).
    pub moving: Vec<usize>,
    pub items: Vec<Item>,
    pub donuts: Vec<Donut>,
    pub mallows: Vec<Mallow>,
    pub spinners: Vec<Spinner>,
    pub checkpoints: Vec<Checkpoint>,
    pub fridge: Option<Fridge>,
    pub decos: Vec<Deco>,
    pub clouds: Vec<Cloud>,
    pub hints: Vec<Hint>,
    pub spawn: Vec3,
    pub spawn_yaw: f32,
    pub sea_y: f32,
    pub theme: Theme,
    pub route: Vec<RouteStep>,
    pub time: f32,
    /// Länge des letzten Simulationsschritts (für die Zeit zwischen zwei
    /// Schritten, siehe [`World::render_time`]).
    pub last_dt: f32,
}

/// So weit reicht ein Mesh um seinen Ursprung, `s`-fach vergrössert (mit
/// etwas Luft für das Runden).
#[inline(never)]
fn umkreis(store: &MeshStore, m: MeshId, s: f32) -> f32 {
    let b = store.get(m).bounds;
    (b.center.length() + b.radius) * s + 0.5
}

impl World {
    #[cfg_attr(target_os = "espidf", optimize(size))]
    pub fn build(def: &LevelDef, store: &mut MeshStore, a: &Assets) -> World {
        let mut w = World {
            collision: CollisionWorld::new(),
            platforms: Vec::new(),
            moving: Vec::new(),
            items: Vec::new(),
            donuts: Vec::new(),
            mallows: Vec::new(),
            spinners: Vec::new(),
            checkpoints: Vec::new(),
            fridge: None,
            decos: Vec::new(),
            clouds: Vec::new(),
            hints: Vec::new(),
            spawn: Vec3::ZERO,
            spawn_yaw: 0.0,
            sea_y: -8.0,
            theme: Theme::Kitchen,
            route: Vec::new(),
            time: 0.0,
            last_dt: 0.0,
        };
        let box_shape = |pos: Vec3, size: Vec3| {
            Shape::Box(Aabb::new(
                Vec3::new(pos.x - size.x * 0.5, pos.y - size.z, pos.z - size.y * 0.5),
                Vec3::new(pos.x + size.x * 0.5, pos.y, pos.z + size.y * 0.5),
            ))
        };
        let mut seed = 1u32;
        for d in &def.defs {
            seed = seed.wrapping_add(7919);
            match d {
                Def::Spawn { pos, yaw } => {
                    w.spawn = *pos;
                    w.spawn_yaw = *yaw;
                }
                Def::Sea { y } => w.sea_y = *y,
                Def::Cake { pos, size, style } => {
                    let (base, detail) = assets::cake(*size, *style, seed);
                    let (mesh, detail) = (store.add(base), store.add(detail));
                    w.add_platform(mesh, Some(detail), *pos, box_shape(*pos, *size), None, 1.0);
                }
                Def::Cookie { pos, r, h } => {
                    let (base, chips) = assets::cookie(*r, *h, seed);
                    let (mesh, chips) = (store.add(base), store.add(chips));
                    let shape = Shape::Cylinder { center: pos.xz(), radius: *r, y_min: pos.y - h, y_max: pos.y };
                    w.add_platform(mesh, Some(chips), *pos, shape, None, 0.5);
                }
                Def::Choco { pos, size } => {
                    let mesh = store.add(assets::choco_bar(*size));
                    w.add_platform(mesh, None, *pos, box_shape(*pos, *size), None, 0.35);
                }
                Def::Wafer { pos, size, delta, period, phase } => {
                    let mesh = store.add(assets::wafer(*size));
                    let m = Motion { delta: *delta, period: *period, phase: *phase };
                    w.add_platform(mesh, None, *pos, box_shape(*pos, *size), Some(m), 0.55);
                }
                Def::Cherry(p) => w.items.push(Item {
                    kind: ItemKind::Cherry,
                    pos: *p,
                    taken: false,
                    pop: 0.0,
                    phase: p.x * 0.7 + p.z * 0.3,
                }),
                Def::Ice(p) => {
                    w.items.push(Item { kind: ItemKind::Ice, pos: *p, taken: false, pop: 0.0, phase: p.x + p.z })
                }
                Def::Donut { pos, delta, speed } => w.donuts.push(Donut {
                    start: *pos,
                    delta: *delta,
                    speed: *speed,
                    s: 0.0,
                    dir: 1.0,
                    hop: 0.0,
                    pos: *pos,
                    prev_pos: *pos,
                    facing: 0.0,
                    prev_facing: 0.0,
                    alive: true,
                    squash: 0.0,
                    jiggle: Spring::REST,
                }),
                Def::Mallow(p) => {
                    let c = w.collision.add(Collider::new(
                        Shape::Cylinder { center: p.xz(), radius: 0.72, y_min: p.y, y_max: p.y + 0.62 },
                        TAG_MALLOW,
                    ));
                    w.mallows.push(Mallow { pos: *p, collider: c, squash: 0.0, squash_vel: 0.0, oval: Spring::REST });
                }
                Def::Spinner { pos, length, speed } => {
                    w.collision.add(Collider::new(
                        Shape::Cylinder { center: pos.xz(), radius: 0.3, y_min: pos.y, y_max: pos.y + 1.1 },
                        TAG_STATIC,
                    ));
                    let bar = store.add(assets::spinner_bar(*length));
                    w.spinners.push(Spinner {
                        pos: *pos,
                        length: *length,
                        speed: *speed,
                        angle: 0.0,
                        prev_angle: 0.0,
                        bar,
                    });
                }
                Def::Checkpoint(p) => w.checkpoints.push(Checkpoint { pos: *p, active: false, wobble: 0.0, enabled: true }),
                Def::Fridge { pos, yaw, style } => {
                    let local = Aabb::new(Vec3::new(-1.1, 0.0, -0.7), Vec3::new(1.1, 3.3, 0.95));
                    let world_box = local.transformed(&Mat4::from_trs(*pos, Quat::from_rotation_y(*yaw), Vec3::ONE));
                    w.collision.add(Collider::new(Shape::Box(world_box), TAG_FRIDGE));
                    w.fridge = Some(Fridge { pos: *pos, yaw: *yaw, style: *style, door: 0.0, prev_door: 0.0 });
                }
                Def::Theme(th) => w.theme = *th,
                Def::Block { pos, size, side, top, slippery, motion } => {
                    let mesh = store.add(assets::block(*size, Color::hex(*side), Color::hex(*top)));
                    let motion = (*motion).map(|(delta, period, phase)| Motion { delta, period, phase });
                    let tag = if *slippery && motion.is_none() { Some(TAG_SLIPPERY) } else { None };
                    w.add_platform_tagged(mesh, None, *pos, box_shape(*pos, *size), motion, 0.3, tag);
                }
                Def::Cyl { pos, r, h, side, top, slippery } => {
                    let mesh = store.add(assets::cyl(*r, *h, Color::hex(*side), Color::hex(*top)));
                    let shape = Shape::Cylinder { center: pos.xz(), radius: *r, y_min: pos.y - h, y_max: pos.y };
                    let tag = if *slippery { Some(TAG_SLIPPERY) } else { None };
                    w.add_platform_tagged(mesh, None, *pos, shape, None, 0.3, tag);
                }
                Def::PropBox { pos, size, color } => {
                    let mesh = store.add(assets::prop_box(*size, Color::hex(*color)));
                    w.decos.push(Deco { mesh, model: Mat4::translation(*pos), umkreis: f32::INFINITY, unique: true, baked: false });
                }
                Def::PropCyl { pos, r, h, color } => {
                    let mesh = store.add(assets::prop_cyl(*r, *h, Color::hex(*color)));
                    w.decos.push(Deco { mesh, model: Mat4::translation(*pos), umkreis: f32::INFINITY, unique: true, baked: false });
                }
                Def::HotPlate { pos, r, period, phase } => {
                    let h = 0.4;
                    let cold = store.add(assets::cyl(*r, h, Color::hex(0x55565E), Color::hex(0x2C2C32)));
                    let hot = store.add(assets::cyl(*r, h, Color::hex(0x7A3426), Color::hex(0xFF5A1E)));
                    let shape = Shape::Cylinder { center: pos.xz(), radius: *r, y_min: pos.y - h, y_max: pos.y };
                    w.add_platform_tagged(cold, None, *pos, shape, None, 0.2, None);
                    if let Some(p) = w.platforms.last_mut() {
                        p.heat = Some(Heat { period: *period, phase: *phase, hot_mesh: hot });
                    }
                }
                Def::Crumble { pos, size, side, top } => {
                    let mesh = store.add(assets::block(*size, Color::hex(*side), Color::hex(*top)));
                    w.add_platform_tagged(mesh, None, *pos, box_shape(*pos, *size), None, 0.4, None);
                    if let Some(p) = w.platforms.last_mut() {
                        p.crumble = Some(-1.0);
                    }
                }
                Def::Cocoa(p) => w.items.push(Item {
                    kind: ItemKind::Cocoa,
                    pos: *p,
                    taken: false,
                    pop: 0.0,
                    phase: p.x + p.z,
                }),
                Def::Cane { pos, h } => {
                    let mesh = store.add(assets::candy_cane(*h));
                    let model = Mat4::from_trs(*pos, Quat::from_rotation_y(seed as f32), Vec3::ONE);
                    w.decos.push(Deco { mesh, model, umkreis: f32::INFINITY, unique: true, baked: false });
                }
                Def::Lolly { pos, h, color } => {
                    let mesh = store.add(assets::lolly(*h, Color::hex(*color)));
                    let model = Mat4::from_trs(*pos, Quat::from_rotation_y(0.4), Vec3::ONE);
                    w.decos.push(Deco { mesh, model, umkreis: f32::INFINITY, unique: true, baked: false });
                }
                Def::Cupcake { pos, s } => w.decos.push(Deco {
                    mesh: a.cupcake,
                    model: Mat4::from_trs(*pos, Quat::from_rotation_y(seed as f32 * 0.1), Vec3::splat(*s)),
                    umkreis: f32::INFINITY,
                    unique: false,
                    baked: false,
                }),
                Def::Cloud { pos, s } => w.clouds.push(Cloud { base: *pos, scale: *s, phase: pos.x * 0.37 }),
                Def::Hint { pos, r, text } => w.hints.push(Hint { pos: *pos, r: *r, text: text.clone() }),
                Def::Route(step) => w.route.push(*step),
            }
        }
        w
    }

    fn add_platform(
        &mut self,
        mesh: MeshId,
        detail: Option<MeshId>,
        origin: Vec3,
        shape: Shape,
        motion: Option<Motion>,
        softness: f32,
    ) {
        self.add_platform_tagged(mesh, detail, origin, shape, motion, softness, None);
    }

    /// Wie [`World::add_platform`], mit eigener Kennung (z. B. glatt).
    fn add_platform_tagged(
        &mut self,
        mesh: MeshId,
        detail: Option<MeshId>,
        origin: Vec3,
        shape: Shape,
        motion: Option<Motion>,
        softness: f32,
        tag: Option<u32>,
    ) {
        let tag = tag.unwrap_or(if motion.is_some() { TAG_MOVING } else { TAG_STATIC });
        // Grosse Plattformen sind träger und wackeln weniger.
        let ext = shape.aabb().max - shape.aabb().min;
        let softness = softness / (1.0 + 0.08 * ext.x.max(ext.z));
        let collider = self.collision.add(Collider::new(shape, tag));
        if motion.is_some() {
            self.moving.push(self.platforms.len());
        }
        self.platforms.push(Platform {
            mesh,
            detail,
            collider,
            origin,
            umkreis: f32::INFINITY,
            motion,
            offset: Vec3::ZERO,
            prev_offset: Vec3::ZERO,
            wobble: Spring::REST,
            softness,
            heat: None,
            crumble: None,
        });
    }

    /// Brennt das Licht in alle unbeweglich ausgerichteten Meshes ein
    /// (Plattformen werden nur verschoben, nie gedreht). Spart pro Frame die
    /// Beleuchtung tausender Flächen.
    #[cfg_attr(target_os = "espidf", optimize(size))]
    pub fn bake_static(&mut self, store: &mut MeshStore, env: &Environment) {
        for p in &mut self.platforms {
            p.umkreis = 0.0;
            for m in [Some(p.mesh), p.heat.map(|h| h.hot_mesh), p.detail].into_iter().flatten() {
                spatz::render::bake_lighting(store.get_mut(m), &Mat4::IDENTITY, env);
                p.umkreis = p.umkreis.max(umkreis(store, m, 1.0));
            }
        }
        for d in &mut self.decos {
            d.umkreis = umkreis(store, d.mesh, d.model.max_scale());
            if d.unique && !d.baked {
                spatz::render::bake_lighting(store.get_mut(d.mesh), &d.model, env);
                d.baked = true;
            }
        }
    }

    /// Setzt alle veränderlichen Zustände zurück (Neustart ohne Neuladen).
    pub fn reset(&mut self) {
        self.time = 0.0;
        self.last_dt = 0.0;
        for p in &mut self.platforms {
            if p.offset != Vec3::ZERO {
                self.collision.colliders[p.collider].move_by(-p.offset);
            }
            self.collision.colliders[p.collider].delta = Vec3::ZERO;
            p.offset = Vec3::ZERO;
            p.prev_offset = Vec3::ZERO;
            p.wobble = Spring::REST;
            if p.crumble.is_some() {
                p.crumble = Some(-1.0);
                self.collision.colliders[p.collider].enabled = true;
            }
        }
        for m in &mut self.mallows {
            m.squash = 0.0;
            m.squash_vel = 0.0;
            m.oval = Spring::REST;
        }
        for i in &mut self.items {
            i.taken = false;
            i.pop = 0.0;
        }
        for d in &mut self.donuts {
            d.alive = true;
            d.squash = 0.0;
            d.s = 0.0;
            d.dir = 1.0;
            d.pos = d.start;
            d.prev_pos = d.start;
            d.jiggle = Spring::REST;
        }
        for c in &mut self.checkpoints {
            c.active = false;
        }
        if let Some(f) = &mut self.fridge {
            f.door = 0.0;
            f.prev_door = 0.0;
        }
    }

    /// Passt das Tempo von Gegnern, beweglichen Plattformen und
    /// Zuckerstangen an (Faktoren relativ zum aktuellen Tempo).
    pub fn scale_speeds(&mut self, enemies: f32, platforms: f32, spinners: f32) {
        for d in &mut self.donuts {
            d.speed *= enemies;
        }
        for p in &mut self.platforms {
            if let Some(m) = &mut p.motion {
                m.period /= platforms;
            }
        }
        for s in &mut self.spinners {
            s.speed *= spinners;
        }
    }

    /// Steht man auf Collider `ci` und ist es eine glühende Herdplatte?
    pub fn is_hot(&self, ci: usize) -> bool {
        self.platforms.iter().any(|p| p.collider == ci && p.heat.is_some_and(|h| h.hot(self.time)))
    }

    /// Spielfigur steht auf Collider `ci`: brüchiges Eis beginnt zu bröckeln.
    pub fn step_on(&mut self, ci: usize) {
        for p in &mut self.platforms {
            if p.collider == ci
                && let Some(t) = &mut p.crumble
                && *t < 0.0
            {
                *t = 0.0;
            }
        }
    }

    /// Bewegungsanteil (0..1) der `i`-ten bewegten Plattform.
    pub fn moving_fraction(&self, i: usize) -> f32 {
        self.moving.get(i).and_then(|&p| self.platforms[p].motion).map(|m| m.fraction(self.time)).unwrap_or(0.0)
    }

    /// Zeit für zeitgesteuerte Animationen (Wippen, Drehen, Wellen) zwischen
    /// den Simulationsschritten – passend zu den interpolierten Positionen
    /// (`prev + alpha · (jetzt − prev)` liegt um `(1 − alpha)` Schritte zurück).
    /// So laufen Animationen auch bei 66 Hz Anzeige und 120 Hz Physik
    /// gleichmässig statt abwechselnd 2 und 3 Schritte weit.
    pub fn render_time(&self, alpha: f32) -> f32 {
        self.time - (1.0 - alpha.clamp(0.0, 1.0)) * self.last_dt
    }

    /// Ein Simulationsschritt für alle Weltobjekte.
    pub fn update(&mut self, dt: f32) {
        self.time += dt;
        self.last_dt = dt;
        let t = self.time;
        for p in &mut self.platforms {
            p.prev_offset = p.offset;
            if let Some(m) = p.motion {
                let new = m.delta * m.fraction(t);
                self.collision.colliders[p.collider].move_by(new - p.offset);
                p.offset = new;
            }
            if let Some(c) = &mut p.crumble
                && *c >= 0.0
            {
                *c += dt;
                let gone = *c > CRUMBLE_DELAY && *c < CRUMBLE_DELAY + CRUMBLE_BACK;
                self.collision.colliders[p.collider].enabled = !gone;
                if *c >= CRUMBLE_DELAY + CRUMBLE_BACK {
                    *c = -1.0;
                }
            }
            if p.wobble != Spring::REST {
                p.wobble.step(p.wobble_omega(), 0.12, dt);
                p.wobble.limit(0.12);
                if p.wobble.amplitude(p.wobble_omega()) < 2e-4 {
                    p.wobble = Spring::REST;
                }
            }
        }
        for d in &mut self.donuts {
            d.prev_pos = d.pos;
            d.prev_facing = d.facing;
            if !d.alive {
                continue;
            }
            d.jiggle.step(3.6 * TAU, 0.13, dt);
            d.jiggle.limit(0.35);
            if d.squash > 0.0 {
                d.squash += dt;
                if d.squash > 0.6 {
                    d.alive = false;
                }
                continue;
            }
            let len = d.delta.length().max(0.01);
            d.s += d.dir * d.speed * dt / len;
            if d.s >= 1.0 {
                d.s = 1.0;
                d.dir = -1.0;
            } else if d.s <= 0.0 {
                d.s = 0.0;
                d.dir = 1.0;
            }
            let hops = d.hop as i32;
            d.hop += dt * 2.4;
            if d.hop as i32 != hops {
                // Aufgekommen: der Teig wabbelt platt und federt nach.
                d.jiggle.kick(-2.6);
            }
            let hop_h = abs(sin(d.hop * spatz::math::PI)) * 0.45;
            d.pos = d.start + Vec3::new(d.delta.x, 0.0, d.delta.y) * d.s + Vec3::new(0.0, hop_h, 0.0);
            let dir = d.delta * d.dir;
            let target = atan2(-dir.x, -dir.y);
            d.facing += spatz::math::angle_diff(d.facing, target) * spatz::math::damp_factor(0.08, dt);
        }
        for m in &mut self.mallows {
            // Schwach gedämpfte Feder zurück in die Ruhelage: Marshmallow-Schwabbeln.
            let acc = -m.squash * 260.0 - m.squash_vel * 3.6;
            m.squash_vel += acc * dt;
            m.squash += m.squash_vel * dt;
            m.oval.step(2.7 * TAU, 0.09, dt);
            m.oval.limit(0.25);
        }
        for s in &mut self.spinners {
            s.prev_angle = s.angle;
            s.angle += s.speed * dt;
        }
        for c in &mut self.checkpoints {
            c.wobble = (c.wobble - dt).max(0.0);
        }
        for i in &mut self.items {
            if i.taken {
                i.pop += dt;
            }
        }
        if let Some(f) = &mut self.fridge {
            f.prev_door = f.door;
        }
    }

    /// Fügt alle Weltobjekte der Zeichenliste hinzu.
    pub fn draw(&self, list: &mut DrawList, a: &Assets, alpha: f32, sicht: &Sicht) {
        let t = self.render_time(alpha);
        // Plattformen tragen eingebranntes Licht → unbeleuchtet zeichnen.
        let baked = DrawParams::unlit();
        for p in &self.platforms {
            let mut off = p.prev_offset.lerp(p.offset, alpha);
            if let Some(c) = p.crumble
                && c >= 0.0
            {
                if c < CRUMBLE_DELAY {
                    // Wackeln vor dem Wegbrechen.
                    off.x += sin(c * 70.0) * 0.06 * (c / CRUMBLE_DELAY);
                } else {
                    let f = c - CRUMBLE_DELAY;
                    if f > 1.2 {
                        continue;
                    }
                    off.y -= f * f * 14.0;
                }
            }
            // (beim Nachfedern wächst sie)
            if p.wobble == Spring::REST && !sicht.nah(p.origin + off, p.umkreis, f32::INFINITY) {
                continue;
            }
            let mesh = match p.heat {
                Some(h) if h.hot(t) => h.hot_mesh,
                _ => p.mesh,
            };
            let model = if p.wobble == Spring::REST {
                Mat4::translation(p.origin + off)
            } else {
                // Nachfedern um die Oberseite (lokaler Ursprung): die Lauffläche
                // bleibt, wo sie ist, der Körper staucht und wölbt sich.
                let w = p.wobble.x;
                Mat4::from_trs(p.origin + off, Quat::IDENTITY, Vec3::new(1.0 - 0.5 * w, 1.0 + w, 1.0 - 0.5 * w))
            };
            list.push(mesh, model, baked);
            if let Some(d) = p.detail {
                list.push(d, model, baked.with_lod(DETAIL_LOD));
            }
        }
        for d in self.decos.iter().filter(|d| sicht.nah(d.model.cols[3].xyz(), d.umkreis, SMALL_LOD)) {
            let params = if d.baked { baked } else { DrawParams::OPAQUE };
            list.push(d.mesh, d.model, params.with_lod(SMALL_LOD));
        }
        for c in &self.clouds {
            let p = c.base + Vec3::new(sin(t * 0.07 + c.phase) * 3.0, sin(t * 0.3 + c.phase) * 0.3, 0.0);
            list.add(a.cloud, Mat4::from_trs(p, Quat::from_rotation_y(c.phase), Vec3::splat(c.scale)));
        }
        for i in &self.items {
            if i.taken && i.pop > 0.25 || !sicht.nah(i.pos, KLEIN, SMALL_LOD) {
                continue;
            }
            let bob = sin(t * 2.5 + i.phase) * 0.12;
            let grow = if i.taken { 1.0 + i.pop * 3.0 } else { 1.0 };
            let shrink = if i.taken { (1.0 - i.pop * 4.0).max(0.0) } else { 1.0 };
            let s = Vec3::new(grow * shrink, grow * shrink, grow * shrink);
            let p = i.pos + Vec3::new(0.0, bob + if i.taken { i.pop * 2.0 } else { 0.0 }, 0.0);
            match i.kind {
                ItemKind::Cherry => {
                    let m = Mat4::from_trs(p, Quat::from_rotation_y(t * 2.0 + i.phase), s);
                    // Zwei Detailstufen: nah rund, fern als Oktaeder.
                    if sicht.nah(p, KLEIN, CHERRY_LOD) {
                        list.push(a.cherry, m, DrawParams::lod(CHERRY_LOD));
                    }
                    list.push(a.cherry_far, m, DrawParams::OPAQUE.with_lod_range(CHERRY_LOD, SMALL_LOD));
                }
                ItemKind::Ice => {
                    let r = Quat::from_rotation_y(t * 1.3 + i.phase) * Quat::from_rotation_x(0.5);
                    list.push(a.ice_core, Mat4::from_trs(p, r, s), DrawParams::lod(SMALL_LOD));
                    list.push(a.ice, Mat4::from_trs(p, r, s), DrawParams::BLEND.with_lod(SMALL_LOD));
                }
                ItemKind::Cocoa => {
                    let r = Quat::from_rotation_y(t * 1.1 + i.phase);
                    list.push(a.cocoa, Mat4::from_trs(p - Vec3::new(0.0, 0.25, 0.0), r, s), DrawParams::lod(SMALL_LOD));
                }
            }
        }
        for d in &self.donuts {
            let pos = d.prev_pos.lerp(d.pos, alpha);
            if !d.alive || !sicht.nah(pos, KLEIN, f32::INFINITY) {
                continue;
            }
            let yaw = d.prev_facing + spatz::math::angle_diff(d.prev_facing, d.facing) * alpha;
            let (sy, sxz) = if d.squash > 0.0 {
                let k = (d.squash / 0.15).min(1.0);
                (1.0 - 0.8 * k, 1.0 + 0.5 * k)
            } else if d.jiggle != Spring::REST {
                let sy = 1.0 + d.jiggle.x;
                (sy, 1.0 / spatz::math::sqrt(sy))
            } else {
                (1.0, 1.0)
            };
            let base = Mat4::from_trs(
                pos + Vec3::new(0.0, 0.24 * sy, 0.0),
                Quat::from_rotation_y(yaw),
                Vec3::new(sxz, sy, sxz),
            );
            list.add(a.donut, base);
            if d.squash <= 0.0 {
                for side in [-1.0f32, 1.0] {
                    let eye = base * Mat4::translation(Vec3::new(0.17 * side, 0.12, -0.52));
                    list.push(a.eye_white, eye, DrawParams::unlit());
                    list.push(
                        a.pupil,
                        eye * Mat4::translation(Vec3::new(-0.02 * side, -0.03, -0.012)),
                        DrawParams::unlit(),
                    );
                    let brow = base
                        * Mat4::from_trs(
                            Vec3::new(0.16 * side, 0.27, -0.55),
                            Quat::from_rotation_z(0.45 * side),
                            Vec3::ONE,
                        );
                    list.add(a.brow, brow);
                }
            }
        }
        for m in &self.mallows {
            let sy = (1.0 - m.squash).clamp(0.4, 1.6);
            let sxz = 1.0 / sqrt(sy.max(0.5));
            let o = m.oval.x;
            list.add(a.mallow, Mat4::from_trs(m.pos, Quat::IDENTITY, Vec3::new(sxz * (1.0 + o), sy, sxz * (1.0 - o))));
        }
        for s in &self.spinners {
            list.add(a.spinner_post, Mat4::translation(s.pos));
            let ang = s.prev_angle + (s.angle - s.prev_angle) * alpha;
            list.add(
                s.bar,
                Mat4::from_trs(s.pos + Vec3::new(0.0, Spinner::BAR_Y, 0.0), Quat::from_rotation_y(ang), Vec3::ONE),
            );
        }
        for c in self.checkpoints.iter().filter(|c| c.enabled) {
            let wob = sin(c.wobble * 25.0) * c.wobble * 0.6;
            let m = Mat4::from_trs(c.pos, Quat::from_rotation_y(t * 0.8) * Quat::from_rotation_z(wob), Vec3::ONE);
            list.add(if c.active { a.popsicle_on } else { a.popsicle_off }, m);
        }
        if let Some(f) = &self.fridge {
            let base = Mat4::from_trs(f.pos, Quat::from_rotation_y(f.yaw), Vec3::ONE);
            list.add(a.fridge, base);
            let door = f.prev_door + (f.door - f.prev_door) * alpha;
            let hinge =
                base * Mat4::from_trs(Vec3::new(-1.08, 0.0, 0.79), Quat::from_rotation_y(-door * 1.9), Vec3::ONE);
            list.add(a.fridge_door, hinge);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::level;

    #[test]
    fn builtin_level_builds() {
        let def = level::parse(&level::text(0)).unwrap();
        let mut store = MeshStore::new();
        let a = Assets::build(&mut store);
        let mut w = World::build(&def, &mut store, &a);
        assert!(w.fridge.is_some());
        assert!(w.moving.len() >= 2);
        assert!(!w.route.is_empty());
        for _ in 0..600 {
            w.update(1.0 / 120.0);
        }
        // Bewegte Plattformen bleiben im erlaubten Bereich.
        for &i in &w.moving {
            let p = &w.platforms[i];
            let m = p.motion.unwrap();
            assert!(p.offset.length() <= m.delta.length() + 1e-3);
        }
        w.reset();
        assert_eq!(w.time, 0.0);
    }
}
