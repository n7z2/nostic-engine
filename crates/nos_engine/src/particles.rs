//! Particles: dust, smoke, sparks, rain. An emitter is an object in the level, or a
//! component of one ([`Particles`]); it also runs while editing. One can play a
//! particle system instead, several emitters kept in a file ([`system`]), and game
//! code plays those where it wants and starts and stops any of them
//! (`particles.spawn_at`, `activate`, `deactivate`: Unreal's Niagara components).
//!
//! Like on the PS2 they're small squares that face the camera, worked out on the
//! processor, all of one emitter a single mesh; or, an emitter's Simulate On set to
//! Graphics Card, for tens of thousands, on the graphics card ([`gpu`]).

pub mod gpu;
pub mod system;

use std::{borrow::Cow, collections::HashMap, sync::Arc};

use avian3d::prelude::{SpatialQueryFilter, SpatialQueryPipeline};
use bevy::{
    asset::RenderAssetUsages,
    ecs::{entity_disabling::Disabled, system::SystemParam},
    pbr::NotShadowCaster,
    prelude::*,
    render::{
        mesh::{Indices, PrimitiveTopology},
        render_resource::{Extent3d, TextureDimension, TextureFormat},
        storage::ShaderStorageBuffer,
        view::{NoFrustumCulling, RenderLayers},
    },
};
use serde::{Deserialize, Serialize};

use crate::{
    level::{components::kind_of, opening::MadeBy, LevelObject, ObjectComponent, ObjectKind},
    physics::ColliderOwner,
    render::{linear_rgb, NosCamera, NosMaterial},
    shadows::Effect,
    EngineMode,
};
pub use system::{
    ColorKey, Emitter, EmitterSetting, EmitterStart, LifeKey, ParameterBinding, ParameterValue, ParticleEvent, ParticleSystem, UserParameter,
    PARTICLE_SYSTEM_EXTENSION,
};
use system::{number_at, ParticleSystems};

/// Most one emitter can have at a time.
const MOST: usize = 3000;

/// Most rays all particles that hit the level ([`ParticleCollision`]) cast in a frame.
/// Past it, each emitter gets its share of them by how many particles it has out, and
/// gives them to its particles in turn from one frame to the next (each frame starting
/// where the last one's ended): those without one go on without hitting anything in
/// that frame, and have one in a frame or two.
pub const MOST_RAYS_A_FRAME: usize = 4000;

/// Most particle systems starts ([`EmitterStart::system`]) play in a frame: those past it
/// aren't played.
pub const MOST_PLAYED_A_FRAME: usize = 16;

/// Most particle systems played by starts ([`EmitterStart::system`]) at once: those past
/// it aren't played. Each goes once done, as what played it starts again from its
/// beginning (a reset, the Particle System tab's Restart), and as play starts and stops.
pub const MOST_PLAYED: usize = 64;

/// How fast, in metres per second, a bouncing particle must come at a surface for it to
/// be a hit (bounce, and start others): slower, it lies or slides on it.
const RESTS_BELOW: f32 = 0.3;

/// How far from a surface a particle that bounced off it is put, in metres.
const OFF_SURFACE: f32 = 0.002;

pub struct ParticlesPlugin;

impl Plugin for ParticlesPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(gpu::OnCardPlugin)
            .init_resource::<ParticleSystems>()
            .add_systems(Update, (system::read_changed_files, begin, match_clouds, simulate, finish).chain())
            // What plays starts again as play starts and stops, as the level is new then.
            .add_systems(OnEnter(EngineMode::Playing), start_all_again)
            .add_systems(OnExit(EngineMode::Playing), (start_all_again, forget_values))
            .add_systems(crate::level::opening::LevelClosedInPlay, end_spawned_with_level);
    }
}

/// Settings of an emitter. Colours are sRGB with alpha.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Particles {
    /// A particle system (a `.particles.ron` file of `assets/`) played here instead
    /// of these settings: its emitters, each with its own. Unreal: a Niagara
    /// component's System asset.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub system: Option<String>,
    /// Values of its particle system's user parameters ([`ParticleSystem::parameters`])
    /// set here, a Particles object or component of the level: over the system's defaults,
    /// under what game code sets (`particles.set_number`), kept through Stop. Unreal: a
    /// Niagara component's User Parameters overridden in its Details.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub parameter_values: Vec<UserParameter>,
    /// New ones per second.
    pub rate: f32,
    /// Given off at once as it starts, and as it starts again (`repeat`). Unreal:
    /// Spawn Burst Instantaneous.
    #[serde(skip_serializing_if = "is_zero")]
    pub burst: u32,
    /// Seconds it gives off particles for, then stops (those out live on); 0 for as
    /// long as it's on. Unreal: an emitter's Loop Duration.
    #[serde(skip_serializing_if = "is_nothing")]
    pub duration: f32,
    /// After its duration it starts again, with its burst. Unreal: Loop Behavior
    /// Infinite (off: Once).
    #[serde(skip_serializing_if = "is_off")]
    pub repeat: bool,
    /// Seconds it waits before it starts. Unreal: Loop Delay.
    #[serde(skip_serializing_if = "is_nothing")]
    pub delay: f32,
    /// Seconds each one lives: random between these.
    pub life: [f32; 2],
    /// Size of the box they appear in, in metres.
    pub area: [f32; 3],
    /// Metres per second, along the object's axes.
    pub speed: [f32; 3],
    /// Random extra speed in every direction.
    pub spread: f32,
    /// 1 falls like a stone, below 0 rises.
    pub gravity: f32,
    /// Slows down by itself.
    pub drag: f32,
    /// Wanders around, in metres per second.
    pub wander: f32,
    /// Metres, at the start and the end of its life.
    pub size: [f32; 2],
    pub color: [f32; 4],
    pub end_color: [f32; 4],
    /// Its size in metres over its life, in place of `size`. Unreal: Scale Sprite
    /// Size by a curve.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub size_over_life: Vec<LifeKey>,
    /// Its colour over its life, in place of `color` and `end_color` (and of its
    /// soft start). Unreal: Color from a curve.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub color_over_life: Vec<ColorKey>,
    /// How fast it goes over its life, times its speed (1 as given off). Unreal:
    /// Scale Velocity by a curve.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub speed_over_life: Vec<LifeKey>,
    /// `None` is a soft round dot.
    pub texture: Option<String>,
    /// Full brightness; otherwise light falls on them.
    pub glow: bool,
    /// Brightens what's behind it: fire, sparks.
    pub add: bool,
    /// Stretched along their way: seconds of movement. Rain.
    pub streak: f32,
    /// What they do as they hit the level while playing; off unless it says.
    #[serde(skip_serializing_if = "ParticleCollision::is_default")]
    pub collision: ParticleCollision,
    /// Where they're worked out: on the graphics card for many more (rain, snow, dust),
    /// with less they can do there. Unreal: an emitter's Sim Target.
    #[serde(skip_serializing_if = "SimulateOn::is_processor")]
    pub simulate_on: SimulateOn,
}

/// Where an emitter's particles are worked out. Unreal: an emitter's Sim Target (CPU Sim,
/// GPU Compute Sim); Unity: the Particle System or the VFX Graph; Godot: CPUParticles3D
/// or GPUParticles3D.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SimulateOn {
    /// On the processor, each one: everything an emitter can do, at most 3000 out at once.
    #[default]
    Processor,
    /// On the graphics card ([`gpu`]), for tens of thousands, at most
    /// [`gpu::MOST_ON_GRAPHICS_CARD`] out at once: everything but hitting the level
    /// (Collision) and starting or being started by others (Starts), which the processor
    /// does. Not sorted from far to near.
    GraphicsCard,
}

impl SimulateOn {
    fn is_processor(&self) -> bool {
        *self == Self::Processor
    }
}

/// Whether an emitter's particles hit the level while playing, and what they do then:
/// die there, or bounce. Each one casts a ray along its way each frame against what's
/// solid to Sight rays (as `physics.cast_ray`: the play-time physics, nothing while
/// editing), at most [`MOST_RAYS_A_FRAME`] in all, so it's off unless asked for. A hit
/// can start others ([`ParticleEvent::Hit`]). Unreal: Niagara's Collision module (CPU
/// scene traces, Collision Response Bounce / Kill, Restitution, Friction); Unity: the
/// Collision module (World; Bounce, Dampen, a Lifetime Loss of 1 to die).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ParticleCollision {
    /// They hit the level.
    pub on: bool,
    pub response: HitResponse,
    /// Bounce: how fast it comes off, of how fast it hit: 0 stays on the surface, 1
    /// comes off as fast. Unreal: Restitution; Unity: Bounce.
    pub bounciness: f32,
    /// Bounce: how much of its speed along the surface it loses on each hit, 0 to 1.
    /// Unreal: Friction; Unity: Dampen.
    pub friction: f32,
}

impl Default for ParticleCollision {
    fn default() -> Self {
        Self { on: false, response: HitResponse::Bounce, bounciness: 0.4, friction: 0.2 }
    }
}

impl ParticleCollision {
    fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// What a particle does as it hits the level ([`ParticleCollision`]). Unreal: Niagara's
/// Collision Response.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum HitResponse {
    /// Comes off it, with its bounciness and friction.
    #[default]
    Bounce,
    /// Dies there (its Death too). Unreal: Kill; Unity: a Lifetime Loss of 1.
    Die,
}

fn is_zero(value: &u32) -> bool {
    *value == 0
}

fn is_nothing(value: &f32) -> bool {
    *value == 0.0
}

fn is_off(value: &bool) -> bool {
    !*value
}

impl Default for Particles {
    fn default() -> Self {
        Self::smoke()
    }
}

impl Particles {
    pub fn smoke() -> Self {
        Self {
            system: None,
            parameter_values: Vec::new(),
            rate: 12.0,
            burst: 0,
            duration: 0.0,
            repeat: false,
            delay: 0.0,
            life: [2.5, 4.0],
            area: [0.2, 0.05, 0.2],
            speed: [0.0, 0.6, 0.0],
            spread: 0.15,
            gravity: 0.0,
            drag: 0.2,
            wander: 0.15,
            size: [0.15, 0.9],
            color: [0.45, 0.45, 0.48, 0.35],
            end_color: [0.35, 0.35, 0.38, 0.0],
            size_over_life: Vec::new(),
            color_over_life: Vec::new(),
            speed_over_life: Vec::new(),
            texture: None,
            glow: true,
            add: false,
            streak: 0.0,
            collision: ParticleCollision::default(),
            simulate_on: SimulateOn::Processor,
        }
    }

    /// Specks that hang in the air of a room.
    pub fn dust() -> Self {
        Self {
            rate: 14.0,
            life: [5.0, 9.0],
            area: [4.0, 2.2, 4.0],
            speed: [0.0, -0.02, 0.0],
            spread: 0.04,
            drag: 0.0,
            wander: 0.05,
            size: [0.012, 0.012],
            color: [0.9, 0.88, 0.8, 0.55],
            end_color: [0.9, 0.88, 0.8, 0.0],
            ..Self::smoke()
        }
    }

    pub fn fire() -> Self {
        Self {
            rate: 45.0,
            life: [0.5, 1.0],
            area: [0.3, 0.05, 0.3],
            speed: [0.0, 1.3, 0.0],
            spread: 0.25,
            wander: 0.3,
            size: [0.38, 0.08],
            color: [1.0, 0.55, 0.15, 0.8],
            end_color: [0.8, 0.1, 0.02, 0.0],
            add: true,
            ..Self::smoke()
        }
    }

    pub fn sparks() -> Self {
        Self {
            rate: 25.0,
            life: [0.3, 0.9],
            area: [0.03; 3],
            speed: [0.0, 1.5, 0.0],
            spread: 2.2,
            gravity: 1.0,
            drag: 0.0,
            wander: 0.0,
            size: [0.025, 0.012],
            color: [1.0, 0.85, 0.5, 1.0],
            end_color: [1.0, 0.35, 0.1, 0.6],
            add: true,
            streak: 0.04,
            ..Self::smoke()
        }
    }

    /// Emit it above the place it should fall on.
    pub fn rain() -> Self {
        Self {
            rate: 500.0,
            life: [0.9, 1.0],
            area: [10.0, 0.5, 10.0],
            speed: [0.6, -9.0, 0.0],
            spread: 0.3,
            drag: 0.0,
            wander: 0.0,
            size: [0.012, 0.012],
            color: [0.65, 0.72, 0.85, 0.35],
            end_color: [0.65, 0.72, 0.85, 0.35],
            streak: 0.05,
            ..Self::smoke()
        }
    }

    pub fn snow() -> Self {
        Self {
            rate: 120.0,
            life: [5.0, 6.0],
            area: [10.0, 0.5, 10.0],
            speed: [0.2, -1.1, 0.0],
            spread: 0.15,
            drag: 0.0,
            wander: 0.4,
            size: [0.035, 0.035],
            color: [0.95, 0.96, 1.0, 0.9],
            end_color: [0.95, 0.96, 1.0, 0.7],
            ..Self::smoke()
        }
    }

    /// Low over the floor.
    pub fn mist() -> Self {
        Self {
            rate: 5.0,
            life: [7.0, 11.0],
            area: [6.0, 0.2, 6.0],
            speed: [0.08, 0.0, 0.03],
            spread: 0.05,
            wander: 0.06,
            size: [1.6, 2.6],
            color: [0.5, 0.54, 0.62, 0.13],
            end_color: [0.5, 0.54, 0.62, 0.0],
            ..Self::smoke()
        }
    }
}

impl Particles {
    /// How many rounds have begun `clock` seconds after it started (each with its
    /// burst: one unless it repeats), and whether it gives off particles then.
    fn rounds_at(&self, clock: f32) -> (u32, bool) {
        let since = clock - self.delay.max(0.0);
        if since < 0.0 {
            return (0, false);
        }
        if self.duration <= 0.0 {
            return (1, true);
        }
        let round = (since / self.duration).floor().min(u32::MAX as f32 - 1.0) as u32 + 1;
        match self.repeat {
            true => (round, true),
            false => (1, round == 1),
        }
    }

    /// It gives off nothing more after `clock` seconds: its duration is over and it
    /// doesn't repeat.
    fn done_at(&self, clock: f32) -> bool {
        self.duration > 0.0 && !self.repeat && clock >= self.delay.max(0.0) + self.duration
    }

    /// It gives off particles all the time from its start, so it's shown as if it had
    /// been there a while: dust, rain, a chimney's smoke.
    fn is_steady(&self) -> bool {
        self.rate > 0.0 && self.duration <= 0.0 && self.delay <= 0.0 && self.burst == 0
    }

    /// It gives off nothing by itself (no rate, no burst): only what other emitters
    /// start in it ([`EmitterStart`]), so it's done whenever it has nothing out.
    fn gives_off_nothing(&self) -> bool {
        self.rate <= 0.0 && self.burst == 0
    }
}

#[derive(Clone, Copy, Debug)]
struct Particle {
    at: Vec3,
    speed: Vec3,
    age: f32,
    life: f32,
    /// Its own place in the wandering.
    seed: f32,
}

/// A particle system made by game code (`particles.spawn_at`): it goes once it's done,
/// unless spawned without Auto Destroy. Unreal: a Niagara component spawned by
/// `SpawnSystemAtLocation`.
#[derive(Component, Clone, Debug, PartialEq)]
pub struct SpawnedParticles {
    /// Its file in `assets/`.
    pub system: String,
    /// It goes once it's done ([`ParticleSpawnOptions::auto_destroy`]).
    pub auto_destroy: bool,
}

/// How game code's `particles.spawn_at_with` and `spawn_attached_with` play a particle
/// system; the default as `spawn_at` does. Unreal: `SpawnSystemAtLocation`'s
/// `bAutoDestroy` and `bAutoActivate`; Unity: a particle system's Stop Action Destroy and
/// Play On Awake.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ParticleSpawnOptions {
    /// It goes by itself once it's done. Off, it stays, done (`particles.is_active`
    /// false), to be activated again, until the level closes, play stops or `world.despawn`
    /// destroys it.
    pub auto_destroy: bool,
    /// It starts giving off particles at once. Off, it waits, giving off nothing, until
    /// `particles.activate`; it isn't done (or gone) before that.
    pub auto_activate: bool,
}

impl Default for ParticleSpawnOptions {
    fn default() -> Self {
        Self { auto_destroy: true, auto_activate: true }
    }
}

/// A particle system played in a tool's picture, at its middle, as the editor's Particle
/// System tab shows one ([`crate::widget::look::ModelLook::particles`]). Unreal: the
/// Niagara editor's preview viewport.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ParticlesLook {
    /// Its file in `assets/`: what plays it in the level plays the same, edits too
    /// ([`play_edited`]).
    pub system: String,
    /// Started again from its beginning once it's done (Unreal: the preview's Looping).
    pub looping: bool,
    /// Counted up to start it again from its beginning now, what's out cleared away.
    pub restarts: u32,
    /// Seconds since it last started, and how many particles are out: the engine's to
    /// say, as the picture is drawn.
    pub time: f32,
    pub out: usize,
}

/// Plays a [`ParticlesLook`]'s system in a tool's picture: as what game code spawns, but
/// it stays once done, to be started again.
#[derive(Component, Clone, Debug, PartialEq)]
pub(crate) struct LookParticles {
    pub(crate) system: String,
}

/// Particles playing: a Particles object or component of the level, or what game code
/// spawned, with the clouds that show its emitters. On until game code deactivates it
/// or every emitter is done; Unreal: a Niagara component's active state.
#[derive(Component, Debug, Default)]
pub(crate) struct ParticleSource {
    clouds: Vec<Entity>,
    /// What the clouds were made for: its system's file ("" for its own settings) and
    /// how many emitters it has.
    made_for: Option<(String, usize)>,
    /// Off: gives off nothing new (`particles.deactivate`, or done).
    pub(crate) inactive: bool,
    /// Counted up each time it starts again from its beginning.
    pub(crate) starts: u32,
    /// Counted up each time its particles out are cleared away.
    pub(crate) clears: u32,
    /// Spawned without Auto Activate and not activated since: it isn't done, so it
    /// doesn't go.
    pub(crate) waiting: bool,
    /// Its particle system's user parameters as game code set them
    /// (`particles.set_number`), one a name; the others are their defaults. Forgotten as
    /// play stops. Unreal: a Niagara component's override parameters.
    pub(crate) values: Vec<UserParameter>,
}

impl ParticleSource {
    /// Starts it from its beginning (its delay, its burst) if it's off, or with
    /// `reset` in any case, its particles out then gone. Unreal:
    /// `UNiagaraComponent::Activate(bReset)`.
    pub(crate) fn activate(&mut self, reset: bool) {
        if reset {
            self.clears = self.clears.wrapping_add(1);
        }
        if reset || self.inactive {
            self.starts = self.starts.wrapping_add(1);
        }
        self.inactive = false;
        self.waiting = false;
    }
}

/// Where an emitter's settings come from.
enum Source<'a> {
    Own(&'a Particles),
    /// A particle system's file, with the values the level gives its user parameters there
    /// ([`Particles::parameter_values`]; none for what game code spawned).
    System(&'a str, &'a [UserParameter]),
}

/// What plays at an object, component, what game code spawned or a tool's picture; none
/// if it isn't particles.
fn source_of<'a>(object: Option<&'a LevelObject>, component: Option<&'a ObjectComponent>, spawned: Option<&'a SpawnedParticles>, looked: Option<&'a LookParticles>) -> Option<Source<'a>> {
    if let Some(spawned) = spawned {
        return Some(Source::System(&spawned.system, &[]));
    }
    if let Some(looked) = looked {
        return Some(Source::System(&looked.system, &[]));
    }
    match kind_of(object, component) {
        Some(ObjectKind::Particles(particles)) => match particles.system.as_deref() {
            Some(system) if !system.is_empty() => Some(Source::System(system, &particles.parameter_values)),
            _ => Some(Source::Own(particles)),
        },
        _ => None,
    }
}

/// The particles of an emitter, on the mesh that shows them.
#[derive(Component)]
struct Cloud {
    source: Entity,
    /// Which emitter of its source's particle system (0 for its own settings).
    emitter: usize,
    particles: Vec<Particle>,
    /// Part of a particle that's still to come.
    due: f32,
    random: u32,
    /// What the material was made for.
    made_for: Option<Particles>,
    /// Seconds since it started, its delay too.
    clock: f32,
    /// Its rounds begun, each with a burst.
    rounds: u32,
    /// Its source's [`ParticleSource::starts`] and [`ParticleSource::clears`] it's of.
    start: u32,
    clear: u32,
    /// Its emitter starts others on a particle's birth, its death, its hitting the level
    /// ([`EmitterStart`]): where they were born, died and hit this frame are kept for them
    /// then (a hit with the surface's normal).
    wants: [bool; 3],
    born: Vec<Vec3>,
    died: Vec<Vec3>,
    hits: Vec<(Vec3, Vec3)>,
    /// Its particles hit the level (counted in the rays' shares, [`MOST_RAYS_A_FRAME`]).
    collided: bool,
    /// The particle the next frame's rays start at, when it hasn't one for each.
    ray_from: usize,
    /// Its particles on the graphics card ([`SimulateOn::GraphicsCard`]), not in
    /// `particles`.
    card: Option<gpu::OnCard>,
}

impl Cloud {
    fn new(source: Entity, emitter: usize) -> Self {
        let seed = source.index().wrapping_mul(2_654_435_769) ^ (emitter as u32).wrapping_mul(40_503);
        Cloud {
            source,
            emitter,
            particles: Vec::new(),
            due: 0.0,
            random: seed | 1,
            made_for: None,
            clock: 0.0,
            rounds: 0,
            start: 0,
            clear: 0,
            wants: [false; 3],
            born: Vec::new(),
            died: Vec::new(),
            hits: Vec::new(),
            collided: false,
            ray_from: 0,
            card: None,
        }
    }

    /// 0 to 1.
    fn random(&mut self) -> f32 {
        // Xorshift: good enough to scatter things.
        self.random ^= self.random << 13;
        self.random ^= self.random >> 17;
        self.random ^= self.random << 5;
        (self.random % 100_000) as f32 / 100_000.0
    }

    fn random_vec(&mut self) -> Vec3 {
        Vec3::new(self.random(), self.random(), self.random()) * 2.0 - 1.0
    }

    /// Starts again from its beginning; `clear` takes its particles away too.
    fn start_again(&mut self, clear: bool) {
        (self.clock, self.rounds, self.due) = (0.0, 0, 0.0);
        if clear {
            self.particles.clear();
            if let Some(card) = &mut self.card {
                card.clear();
            }
        }
    }

    /// How many it has out (on the graphics card: may have, [`gpu::OnCard::out`]).
    fn out(&self) -> usize {
        self.card.as_ref().map_or(self.particles.len(), gpu::OnCard::out)
    }

    /// It has nothing out and gives off nothing more: off, or its duration over.
    fn is_done(&self, settings: &Particles, on: bool) -> bool {
        self.out() == 0 && (!on || settings.done_at(self.clock) || settings.gives_off_nothing())
    }

    /// How many it gives off `dt` seconds on, if `on`: its burst as a round begins, and as
    /// many as its rate has made due; no more than `room`, and none due past `most`.
    fn due_now(&mut self, settings: &Particles, dt: f32, on: bool, room: usize, most: usize) -> usize {
        if !on {
            return 0;
        }
        self.clock += dt;
        let mut new = 0;
        let (rounds, giving) = settings.rounds_at(self.clock);
        if rounds > self.rounds {
            // (Rounds missed in a long frame give one burst.)
            self.rounds = rounds;
            new = (settings.burst.min(most as u32) as usize).min(room);
        }
        match giving {
            true => self.due = (self.due + settings.rate.max(0.0) * dt).min(most as f32),
            false => self.due = 0.0,
        }
        while self.due >= 1.0 {
            self.due -= 1.0;
            if new >= room {
                break;
            }
            new += 1;
        }
        new
    }

    /// [`step`](Self::step) on the graphics card: how many are given off told to it.
    fn step_on_card(&mut self, settings: &Particles, emitter: &GlobalTransform, dt: f32, on: bool) {
        let Some(room) = self.card.as_ref().map(|card| card.room) else { return };
        let new = self.due_now(settings, dt, on, room as usize, gpu::MOST_ON_GRAPHICS_CARD as usize);
        self.random();
        let seed = self.random;
        if let Some(card) = &mut self.card {
            card.step(settings, emitter, dt, new as u32, seed);
        }
    }

    fn give_off(&mut self, settings: &Particles, emitter: &GlobalTransform, dt: f32) {
        if self.particles.len() >= MOST {
            return;
        }
        let place = self.random_vec() * Vec3::from(settings.area) / 2.0;
        let (_, rotation, _) = emitter.to_scale_rotation_translation();
        let extra = self.random_vec().clamp_length_max(1.0) * settings.spread;
        let [shortest, longest] = settings.life;
        let life = shortest + (longest - shortest) * self.random();
        let particle = Particle {
            at: emitter.transform_point(place),
            speed: rotation * Vec3::from(settings.speed) + extra,
            // Not all at the start of the frame.
            age: self.random() * dt,
            life: life.max(0.02),
            seed: self.random() * 100.0,
        };
        if self.wants[0] && self.born.len() < MOST {
            self.born.push(particle.at);
        }
        self.particles.push(particle);
    }

    /// `dt` seconds on; new ones given off only while `on`. Nothing is hit.
    fn step(&mut self, settings: &Particles, emitter: &GlobalTransform, dt: f32, on: bool) {
        self.step_hitting(settings, emitter, dt, on, usize::MAX, &mut |_, _| None);
    }

    /// [`step`](Self::step), particles that hit the level ([`ParticleCollision`]) asking
    /// `hit` whether the line from where one was to where it is now hits something: where,
    /// and the surface's normal there. Only `rays` of them ask, in turn from one frame to
    /// the next.
    #[allow(clippy::too_many_arguments)]
    fn step_hitting(&mut self, settings: &Particles, emitter: &GlobalTransform, dt: f32, on: bool, rays: usize, hit: &mut dyn FnMut(Vec3, Vec3) -> Option<(Vec3, Vec3)>) {
        let new = self.due_now(settings, dt, on, MOST.saturating_sub(self.particles.len()), MOST);
        for _ in 0..new {
            self.give_off(settings, emitter, dt);
        }
        let collision = &settings.collision;
        let hits = &mut self.hits;
        let count = self.particles.len();
        // Past its rays, the next frame's start where this one's end.
        let from = if count == 0 { 0 } else { self.ray_from % count };
        for (nth, p) in self.particles.iter_mut().enumerate() {
            p.age += dt;
            p.speed.y -= 9.81 * settings.gravity * dt;
            p.speed *= (1.0 - settings.drag * dt).max(0.0);
            let t = p.age * 1.3 + p.seed;
            let wander = Vec3::new((t * 1.7).sin(), (t * 1.1 + 2.0).sin() * 0.5, (t * 1.4 + 4.0).sin());
            let pace = number_at(&settings.speed_over_life, p.age / p.life).unwrap_or(1.0);
            let was = p.at;
            p.at += (p.speed * pace + wander * settings.wander) * dt;
            // Its last frame too (its life over within it): it dies where it hits, not past.
            if !collision.on || (nth + count - from) % count >= rays {
                continue;
            }
            let Some((point, normal)) = hit(was, p.at) else { continue };
            // How fast it comes at the surface.
            let into = (-p.speed.dot(normal)).max(0.0);
            let counts = match collision.response {
                HitResponse::Die => {
                    (p.at, p.age) = (point, p.life);
                    true
                }
                HitResponse::Bounce => {
                    let along = p.speed + normal * into;
                    let off = if into >= RESTS_BELOW { into * collision.bounciness.max(0.0) } else { 0.0 };
                    p.speed = along * (1.0 - collision.friction).clamp(0.0, 1.0) + normal * off;
                    p.at = point + normal * OFF_SURFACE;
                    into >= RESTS_BELOW
                }
            };
            if counts && self.wants[2] && hits.len() < MOST {
                hits.push((point, normal));
            }
        }
        if collision.on && rays < count {
            self.ray_from = (from + rays) % count;
        }
        if self.wants[1] {
            let room = MOST.saturating_sub(self.died.len());
            self.died.extend(self.particles.iter().filter(|p| p.age >= p.life).map(|p| p.at).take(room));
        }
        self.particles.retain(|p| p.age < p.life);
    }

    fn draw(&self, settings: &Particles, camera: &GlobalTransform) -> Mesh {
        let count = self.particles.len();
        let mut positions = Vec::with_capacity(count * 4);
        let mut colors = Vec::with_capacity(count * 4);
        let (mut uvs, mut indices) = (Vec::with_capacity(count * 4), Vec::with_capacity(count * 6));
        let (right, up, eye) = (camera.right(), camera.up(), camera.translation());
        let linear = |c: [f32; 4]| linear_rgb(Color::srgb(c[0], c[1], c[2])).extend(c[3]);
        let (first, last) = (linear(settings.color), linear(settings.end_color));
        let keys: Vec<(f32, Vec4)> = settings.color_over_life.iter().map(|key| (key.at, linear(key.color))).collect();
        let mut order: Vec<(f32, &Particle)> =
            self.particles.iter().map(|p| (p.at.distance_squared(eye), p)).collect();
        if !settings.add {
            // The furthest first, or near ones get cut out.
            order.sort_by(|a, b| b.0.total_cmp(&a.0));
        }
        for (_, p) in order {
            let part = p.age / p.life;
            let size = number_at(&settings.size_over_life, part).unwrap_or(settings.size[0] + (settings.size[1] - settings.size[0]) * part);
            let half = size.max(0.0) / 2.0;
            let color = match crate::curve::straight_line_at(keys.iter().copied(), part, |a, b, s| a.lerp(b, s)) {
                Some(color) => color,
                // They appear softly.
                None => first.lerp(last, part) * Vec4::new(1.0, 1.0, 1.0, (p.age / (p.life * 0.15)).min(1.0)),
            };
            let (mut x, mut y) = (*right * half, *up * half);
            if settings.streak > 0.0 {
                y = p.speed * settings.streak / 2.0;
                x = y.cross(eye - p.at).normalize_or(*right) * half;
            }
            let start = positions.len() as u32;
            for (corner, uv) in
                [(-x - y, [0.0, 1.0]), (x - y, [1.0, 1.0]), (x + y, [1.0, 0.0]), (y - x, [0.0, 0.0])]
            {
                positions.push((p.at + corner).to_array());
                uvs.push(uv);
                colors.push(color.to_array());
            }
            indices.extend([start, start + 1, start + 2, start, start + 2, start + 3]);
        }
        let normals = vec![[0.0, 1.0, 0.0]; positions.len()];
        Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
            .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
            .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
            .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uvs)
            .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, colors)
            .with_inserted_indices(Indices::U32(indices))
    }
}

/// Marks what plays particles as it's made or becomes particles: objects and
/// components of their kind, and what game code spawned.
#[allow(clippy::type_complexity)]
fn begin(
    mut commands: Commands,
    new: Query<
        (Entity, Option<&LevelObject>, Option<&ObjectComponent>, Option<&SpawnedParticles>),
        (Without<ParticleSource>, Or<(Changed<LevelObject>, Changed<ObjectComponent>, Added<SpawnedParticles>)>),
    >,
) {
    for (source, object, component, spawned) in &new {
        if source_of(object, component, spawned, None).is_some() {
            commands.entity(source).insert(ParticleSource::default());
        }
    }
}

/// Gives each source a cloud per emitter (one for its own settings), made again when
/// its system's file or how many emitters it has changes; takes them away from what
/// isn't particles any more, and again when its clouds are gone (taken away while game
/// code had it destroyed until Stop). A spawned one with nothing to play goes. The clouds
/// are seen by the cameras that see their source's render layers (a tool's picture).
#[allow(clippy::type_complexity)]
fn match_clouds(
    mut commands: Commands,
    mut sources: Query<(Entity, &mut ParticleSource, Option<&LevelObject>, Option<&ObjectComponent>, Option<&SpawnedParticles>, Option<&LookParticles>, Option<&RenderLayers>)>,
    mut systems: ResMut<ParticleSystems>,
    mut meshes: ResMut<Assets<Mesh>>,
    clouds: Query<(), With<Cloud>>,
) {
    for (entity, mut source, object, component, spawned, looked, layers) in &mut sources {
        let wanted = match source_of(object, component, spawned, looked) {
            None => None,
            Some(Source::Own(_)) => Some(("", 1)),
            Some(Source::System(file, _)) => Some((file, systems.emitters_in(file))),
        };
        let lost = source.clouds.iter().any(|cloud| !clouds.contains(*cloud));
        if source.made_for.as_ref().map(|(file, count)| (file.as_str(), *count)) == wanted && !lost {
            continue;
        }
        let wanted = wanted.map(|(file, count)| (file.to_owned(), count));
        for cloud in source.clouds.drain(..) {
            if let Ok(mut cloud) = commands.get_entity(cloud) {
                cloud.despawn();
            }
        }
        let Some((file, count)) = wanted else {
            commands.entity(entity).remove::<ParticleSource>();
            continue;
        };
        if count == 0 && spawned.is_some() {
            commands.entity(entity).despawn();
            continue;
        }
        for emitter in 0..count {
            let mesh = empty_mesh();
            let cloud = Cloud { start: source.starts, clear: source.clears, ..Cloud::new(entity, emitter) };
            let mut made = commands.spawn((cloud, Effect, Mesh3d(meshes.add(mesh)), Transform::IDENTITY, Visibility::default(), NoFrustumCulling));
            if let Some(layers) = layers {
                made.insert(layers.clone());
            }
            source.clouds.push(made.id());
        }
        source.made_for = Some((file, count));
    }
}

/// The sources whose every cloud was done this frame, for [`finish`].
#[derive(Default)]
struct Done(HashMap<Entity, bool>);

/// Particles an emitter gives off because another's were born, died or hit the level
/// ([`EmitterStart`]): `count` of the cloud's emitter's, at `at` (turned and scaled as
/// their source).
struct Started<'a> {
    cloud: Entity,
    source: Entity,
    /// Its emitter's settings with the user parameters of what plays it in, shared by all it
    /// starts from one start in a frame.
    settings: std::rc::Rc<Cow<'a, Particles>>,
    at: GlobalTransform,
    count: u32,
}

/// A particle system a start plays ([`EmitterStart::system`]), seen by the cameras that
/// see `layers` (a tool's picture's), as what started it.
struct Played {
    file: String,
    at: Transform,
    layers: Option<RenderLayers>,
    by: PlayedByStart,
}

/// A particle system played by a start ([`EmitterStart::system`]): counted, to keep to
/// [`MOST_PLAYED`], and gone as what played it starts again from its beginning.
#[derive(Component, Clone, Copy)]
struct PlayedByStart {
    /// What played it.
    by: Entity,
    /// Its [`ParticleSource::clears`] then.
    clear: u32,
}

/// The share of [`MOST_RAYS_A_FRAME`] for an emitter with `count` particles out, when
/// those that hit the level have `all` out: a ray each while they're no more than it,
/// else by how many it has of them (one at least).
fn ray_share(count: usize, all: usize) -> usize {
    match all <= MOST_RAYS_A_FRAME {
        true => usize::MAX,
        false => (MOST_RAYS_A_FRAME * count / all).max(1),
    }
}

/// What particles hitting the level ([`ParticleCollision`]) and the particle systems
/// starts play need.
#[derive(SystemParam)]
struct Hitting<'w, 's> {
    mode: Res<'w, State<EngineMode>>,
    /// The play-time physics' colliders, as `physics.cast_ray` casts against.
    pipeline: Option<Res<'w, SpatialQueryPipeline>>,
    owners: Query<'w, 's, &'static ColliderOwner>,
    /// Objects game code destroyed until play stops: not hit.
    disabled: Query<'w, 's, (), With<Disabled>>,
    played: Query<'w, 's, (), With<PlayedByStart>>,
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn simulate(
    mut commands: Commands,
    time: Res<Time>,
    mut sources: Query<(
        (Option<&LevelObject>, Option<&ObjectComponent>, Option<&SpawnedParticles>, Option<&LookParticles>),
        &GlobalTransform,
        &InheritedVisibility,
        &mut ParticleSource,
    )>,
    mut clouds: Query<(Entity, &mut Cloud, &Mesh3d, &mut Visibility, Option<&RenderLayers>)>,
    cameras: Query<(&GlobalTransform, &Camera), With<NosCamera>>,
    // A tool's picture's cameras, which see only their own layers.
    tool_cameras: Query<(&GlobalTransform, &RenderLayers), (With<Camera>, Without<NosCamera>)>,
    systems: Res<ParticleSystems>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<NosMaterial>>,
    mut images: ResMut<Assets<Image>>,
    server: Res<AssetServer>,
    show: Option<Res<crate::render::draw_mode::ShowFlags>>,
    mut dot: Local<Option<Handle<Image>>>,
    mut done: Local<Done>,
    hitting: Hitting,
    (mut buffers, mut quads, mut card_steps): (Option<ResMut<Assets<ShaderStorageBuffer>>>, ResMut<gpu::CardQuads>, ResMut<gpu::CardSteps>),
) {
    card_steps.0.clear();
    let shown = show.is_none_or(|s| s.particles);
    let camera = cameras.iter().find(|(_, c)| c.is_active).map(|(at, _)| *at).unwrap_or_default();
    done.0.clear();
    let (mut started, mut played) = (Vec::new(), Vec::new());
    // Particles hit what Sight rays do, while playing (the physics' colliders are there
    // only then), as many rays a frame as MOST_RAYS_A_FRAME.
    let playing = *hitting.mode.get() == EngineMode::Playing;
    let pipeline = hitting.pipeline.as_deref().filter(|_| playing);
    let filter = SpatialQueryFilter::from_mask(crate::collision::SIGHT_LAYER);
    let mut rays = MOST_RAYS_A_FRAME;
    // The particles of what hit the level (as last frame), to share the rays out by.
    let colliding: usize = clouds.iter().filter(|(_, cloud, ..)| cloud.collided).map(|(_, cloud, ..)| cloud.particles.len()).sum();
    let mut hit = |from: Vec3, to: Vec3| -> Option<(Vec3, Vec3)> {
        let pipeline = pipeline?;
        let (direction, length) = Dir3::new_and_length(to - from).ok()?;
        rays = rays.checked_sub(1)?;
        let wanted = |collider: Entity| hitting.owners.get(collider).is_ok_and(|owner| !hitting.disabled.contains(owner.0));
        let mut found = pipeline.cast_ray_predicate(from, direction, length, true, &filter, &wanted)?;
        // One inside something solid (sparks from in a lamp) goes on out of it: a shape is
        // hit at once with no normal, a mesh's faces from inside.
        let inside = pipeline.point_intersections(from, &filter);
        if inside.contains(&found.entity) {
            let wanted = |collider: Entity| wanted(collider) && !inside.contains(&collider);
            found = pipeline.cast_ray_predicate(from, direction, length, true, &filter, &wanted)?;
        }
        let normal = found.normal.normalize_or_zero();
        (found.distance > 0.0 && normal != Vec3::ZERO).then(|| (from + direction * found.distance, normal))
    };
    for (entity, mut cloud, mesh, mut visibility, layers) in &mut clouds {
        let Ok(((object, component, spawned, looked), at, visible, mut source)) = sources.get_mut(cloud.source) else {
            commands.entity(entity).despawn();
            continue;
        };
        // Its settings as its file or Properties has them, and as what plays it has them:
        // with its user parameters' values in (the level's, under game code's).
        let (raw, on, system, level_values) = match source_of(object, component, spawned, looked) {
            Some(Source::Own(settings)) => (settings, true, None, &[][..]),
            Some(Source::System(file, level_values)) => match systems.get(file).and_then(|system| Some((system, system.emitters.get(cloud.emitter)?))) {
                Some((system, emitter)) => (&emitter.particles, emitter.on, Some((system, emitter)), level_values),
                // Made again by `match_clouds`.
                None => continue,
            },
            None => continue,
        };
        let bound = match system {
            Some((system, emitter)) => emitter.bound_settings(&|name| system.value_of_in(name, &[level_values, &source.values])),
            None => Cow::Borrowed(raw),
        };
        let settings = &*bound;
        // On the graphics card: kept room for as many as it may have out (grown as it needs
        // more, those out kept, never made smaller), its quads shared, it casts no shadow;
        // back on the processor, a mesh of its own again.
        let wanted = (settings.simulate_on == SimulateOn::GraphicsCard).then(|| gpu::room_for(settings));
        let room = wanted.map(|wanted| cloud.card.as_ref().map_or(wanted, |card| card.room.max(wanted)));
        let moved = cloud.card.as_ref().map(|card| card.room) != room;
        if moved {
            cloud.particles.clear();
            match room {
                Some(room) => {
                    let buffer = buffers.as_mut().map_or_else(Handle::default, |buffers| buffers.add(gpu::ring(room)));
                    cloud.card = Some(match cloud.card.take() {
                        Some(smaller) => smaller.grown(buffer, room),
                        None => gpu::OnCard::new(buffer, room),
                    });
                    commands.entity(entity).insert((Mesh3d(quads.of(room, &mut meshes)), NotShadowCaster));
                }
                None => {
                    cloud.card = None;
                    commands.entity(entity).insert(Mesh3d(meshes.add(empty_mesh()))).remove::<NotShadowCaster>();
                }
            }
        }
        let on_card = cloud.card.is_some();
        // (On the graphics card it starts nothing.)
        let starts = system.filter(|_| !on_card).map_or(&[][..], |(_, emitter)| &emitter.starts[..]);
        cloud.wants = [ParticleEvent::Birth, ParticleEvent::Death, ParticleEvent::Hit].map(|event| starts.iter().any(|start| start.on == event));
        // (What a tool's picture plays hits nothing of the level, nor what's on the
        // graphics card.)
        let collides = looked.is_none() && settings.collision.on && !on_card;
        let all = if cloud.collided { colliding } else { colliding + cloud.particles.len() };
        let share = ray_share(cloud.particles.len(), all);
        cloud.collided = collides;
        // (A tool's picture shows its own whatever the viewport's show flags say.)
        let visible = visible.get() && (shown || looked.is_some());
        visibility.set_if_neq(if visible { Visibility::Inherited } else { Visibility::Hidden });
        // Out of sight it goes on too, only not drawn, so a one-shot is done there.
        let (start, clear) = (cloud.start != source.starts, cloud.clear != source.clears);
        if start || clear {
            cloud.start_again(clear);
            (cloud.start, cloud.clear) = (source.starts, source.clears);
        }
        // (What game code sets, a user parameter, doesn't start a done one again.)
        let look = |p: &Particles| (p.texture.clone(), p.glow, p.add);
        let changed = cloud.made_for.as_ref() != Some(raw);
        if moved || (changed && cloud.made_for.as_ref().map(look) != Some(look(raw))) {
            let texture = match &settings.texture {
                Some(path) => server.load(path.clone()),
                None => dot.get_or_insert_with(|| images.add(soft_dot())).clone(),
            };
            let material = materials.add(NosMaterial {
                texture: Some(texture),
                unlit: settings.glow,
                vertex_color_is_lighting: false,
                alpha_mode: if settings.add { AlphaMode::Add } else { AlphaMode::Blend },
                particles: cloud.card.as_ref().map_or(crate::render::NO_PARTICLES, |card| card.buffer.clone()),
                ..default()
            });
            commands.entity(entity).insert(MeshMaterial3d(material));
        }
        if changed && cloud.made_for.is_some() && source.inactive && spawned.is_none() {
            // Done, and changed (its Properties, its file saved): shown again.
            source.activate(false);
            cloud.start_again(false);
            cloud.start = source.starts;
        }
        let fresh = cloud.made_for.is_none() || clear;
        if changed {
            cloud.made_for = Some(raw.clone());
        }
        let on = on && !source.inactive;
        if fresh && on && spawned.is_none() && looked.is_none() && settings.is_steady() {
            // As if it had been there for a while.
            let life = settings.life[1].min(20.0);
            match (on_card, collides) {
                (true, _) => (0..60).for_each(|_| cloud.step_on_card(settings, at, life / 60.0, true)),
                (false, true) => (0..60).for_each(|_| cloud.step_hitting(settings, at, life / 60.0, true, usize::MAX, &mut hit)),
                (false, false) => (0..60).for_each(|_| cloud.step(settings, at, life / 60.0, true)),
            }
            // (What those would have started isn't: the others start empty.)
            cloud.born.clear();
            cloud.died.clear();
            cloud.hits.clear();
        }
        match (on_card, collides) {
            (true, _) => cloud.step_on_card(settings, at, time.delta_secs().min(0.1), on),
            (false, true) => cloud.step_hitting(settings, at, time.delta_secs().min(0.1), on, share, &mut hit),
            (false, false) => cloud.step(settings, at, time.delta_secs().min(0.1), on),
        }
        if let Some(card) = cloud.card.as_mut().filter(|card| !card.steps.is_empty() || card.grown_from.is_some()) {
            let (steps, grown_from) = (std::mem::take(&mut card.steps), card.grown_from.take());
            card_steps.0.push(gpu::CardRun { buffer: card.buffer.id(), steps, grown_from });
        }
        let finished = cloud.is_done(settings, on);
        *done.0.entry(cloud.source).or_insert(true) &= finished;
        if let Some((system, _)) = system {
            let (born, died, hits) = (std::mem::take(&mut cloud.born), std::mem::take(&mut cloud.died), std::mem::take(&mut cloud.hits));
            let (scale, rotation, _) = at.to_scale_rotation_translation();
            for start in starts {
                // Where, and the normal of what was hit.
                let places: Box<dyn Iterator<Item = (Vec3, Option<Vec3>)>> = match start.on {
                    ParticleEvent::Birth => Box::new(born.iter().map(|place| (*place, None))),
                    ParticleEvent::Death => Box::new(died.iter().map(|place| (*place, None))),
                    ParticleEvent::Hit => Box::new(hits.iter().map(|(place, normal)| (*place, Some(*normal)))),
                };
                if start.system.is_some() {
                    let Some(file) = start.system_file() else { continue };
                    for (place, normal) in places {
                        if played.len() >= MOST_PLAYED_A_FRAME {
                            break;
                        }
                        if start.chance >= 1.0 || cloud.random() < start.chance {
                            // Up along what it hit; else turned as what started it.
                            let rotation = normal.map_or(rotation, |normal| Quat::from_rotation_arc(Vec3::Y, normal));
                            let by = PlayedByStart { by: cloud.source, clear: source.clears };
                            played.push(Played { file: file.to_owned(), at: Transform { translation: place, rotation, scale }, layers: layers.cloned(), by });
                        }
                    }
                    continue;
                }
                let Some(nth) = system.emitters.iter().position(|other| other.name == start.emitter) else { continue };
                let (Some(&into), Some(other)) = (source.clouds.get(nth), system.emitters.get(nth).filter(|other| other.on)) else { continue };
                let settings = std::rc::Rc::new(other.bound_settings(&|name| system.value_of_in(name, &[level_values, &source.values])));
                for (place, _) in places {
                    if start.count > 0 && (start.chance >= 1.0 || cloud.random() < start.chance) {
                        let at = GlobalTransform::from(Transform { translation: place, rotation, scale });
                        started.push(Started { cloud: into, source: cloud.source, settings: settings.clone(), at, count: start.count });
                    }
                }
            }
        }
        // (On the graphics card it's drawn as it is there; its mesh is changed this frame.)
        if visible && !on_card && !moved {
            // Facing the camera that sees it: a tool's picture's, for one on its layers.
            let seen_from = layers.and_then(|layers| tool_cameras.iter().find(|(_, seeing)| seeing.intersects(layers))).map_or(camera, |(at, _)| *at);
            if let Some(mesh) = meshes.get_mut(&mesh.0) {
                *mesh = cloud.draw(settings, &seen_from);
            }
        }
    }
    // The quads no emitter on the graphics card draws with any more go.
    let used: Vec<u32> = clouds.iter().filter_map(|(_, cloud, ..)| cloud.card.as_ref().map(|card| card.room)).collect();
    quads.keep_only(&used);
    // What was started gives off now, shown from the next frame; its source isn't done.
    for Started { cloud, source, settings, at, count } in started {
        // (What's on the graphics card isn't started.)
        let Ok((_, mut cloud, ..)) = clouds.get_mut(cloud) else { continue };
        if cloud.card.is_some() {
            continue;
        }
        for _ in 0..count {
            if cloud.particles.len() >= MOST {
                break;
            }
            cloud.give_off(&settings, &at, time.delta_secs().min(0.1));
        }
        done.0.insert(source, false);
    }
    // The particle systems starts play, each on its own (gone once done), while there's room.
    let room = MOST_PLAYED.saturating_sub(hitting.played.iter().count());
    for Played { file, at, layers, by } in played.into_iter().take(room) {
        let mut made = commands.spawn((spawned(&file, at, true), by));
        if let Some(layers) = layers {
            made.insert(layers);
        }
        if playing {
            made.insert(crate::actor::SpawnedInPlay);
        }
    }
    for (entity, finished) in done.0.drain() {
        let Ok(((_, _, spawned, _), _, _, mut source)) = sources.get_mut(entity) else { continue };
        if !finished {
            continue;
        }
        if !source.inactive {
            source.inactive = true;
        }
        // (One spawned without Auto Activate isn't done until it's been activated.)
        if spawned.is_some_and(|spawned| spawned.auto_destroy) && !source.waiting {
            commands.entity(entity).insert(Finished);
        }
    }
}

/// A spawned particle system that's done: gone at the end of the frame.
#[derive(Component)]
struct Finished;

/// Spawned particle systems that are done go, with their clouds; and what starts played
/// ([`PlayedByStart`]) as what played it starts again from its beginning (a reset, the
/// tab's Restart), with what that played in turn.
fn finish(mut commands: Commands, done: Query<(Entity, &ParticleSource), With<Finished>>, played: Query<(Entity, &PlayedByStart, &ParticleSource), Without<Finished>>, sources: Query<&ParticleSource>) {
    let mut gone: Vec<Entity> = played.iter().filter(|(_, by, _)| sources.get(by.by).is_ok_and(|source| source.clears != by.clear)).map(|(e, ..)| e).collect();
    let mut nth = 0;
    while nth < gone.len() {
        let of = gone[nth];
        let more: Vec<Entity> = played.iter().filter(|(e, by, _)| by.by == of && !gone.contains(e)).map(|(e, ..)| e).collect();
        gone.extend(more);
        nth += 1;
    }
    let gone = gone.into_iter().filter_map(|e| played.get(e).ok().map(|(e, _, source)| (e, source)));
    for (entity, source) in done.iter().chain(gone) {
        for cloud in &source.clouds {
            if let Ok(mut cloud) = commands.get_entity(*cloud) {
                cloud.despawn();
            }
        }
        commands.entity(entity).despawn();
    }
}

/// Everything that plays particles starts again from its beginning, its particles out
/// cleared: as play starts and stops, when the level's objects begin anew. What starts
/// played while editing goes (what they played while playing goes with what game code
/// spawned).
fn start_all_again(mut commands: Commands, mut sources: Query<(Entity, &mut ParticleSource, Has<PlayedByStart>, Has<crate::actor::SpawnedInPlay>)>) {
    for (entity, mut source, played, in_play) in &mut sources {
        match (played, in_play) {
            (true, false) => {
                for cloud in source.clouds.drain(..) {
                    if let Ok(mut cloud) = commands.get_entity(cloud) {
                        cloud.despawn();
                    }
                }
                commands.entity(entity).despawn();
            }
            _ => source.activate(true),
        }
    }
}

/// What game code set on what plays particles ([`ParticleSource::values`]) is forgotten
/// as play stops; the level's values ([`Particles::parameter_values`]) are kept apart, so
/// they count again from then.
fn forget_values(mut sources: Query<&mut ParticleSource>) {
    for mut source in &mut sources {
        if !source.values.is_empty() {
            source.values.clear();
        }
    }
}

/// Another level opens while playing: what game code spawned goes with the old one,
/// but what's on an object kept across levels or made by one's class.
fn end_spawned_with_level(world: &mut World) {
    let mut spawned = world.query_filtered::<(Entity, Option<&MadeBy>), With<SpawnedParticles>>();
    let spawned: Vec<(Entity, Option<Entity>)> = spawned.iter(world).map(|(e, by)| (e, by.map(|by| by.0))).collect();
    for (e, by) in spawned {
        let kept = |e: Entity| world.get_entity(e).is_ok() && crate::level::opening::is_kept(world, e);
        if !(kept(e) || by.is_some_and(kept)) {
            let clouds = world.get::<ParticleSource>(e).map(|source| source.clouds.clone()).unwrap_or_default();
            for cloud in clouds.into_iter().chain([e]) {
                if let Ok(entity) = world.get_entity_mut(cloud) {
                    entity.despawn();
                }
            }
        }
    }
}

/// Plays the particle system `file` at `at` as `options` say: until it's done, then it
/// goes (game code's `particles.spawn_at`). Gives it; why not if the file can't be read
/// or has no emitters.
pub(crate) fn spawn_system(world: &mut World, file: &str, at: Transform, options: ParticleSpawnOptions) -> Result<Entity, String> {
    if !at.is_finite() {
        return Err("its place isn't one".into());
    }
    let system: Arc<ParticleSystem> = world.get_resource_or_init::<ParticleSystems>().read(file)?;
    if system.emitters.is_empty() {
        return Err(format!("{file} has no emitters"));
    }
    let made = world.spawn(spawned(file, at, options.auto_destroy)).id();
    if !options.auto_activate {
        let mut source = world.get_mut::<ParticleSource>(made).expect("just made");
        (source.inactive, source.waiting) = (true, true);
    }
    Ok(made)
}

/// Sets the user parameter `name` of the particle system playing at `entity` (a Particles
/// object or component, a spawned one) to `value` there, from the next frame until play
/// stops; why not if it plays none, or one without a parameter of that name and kind.
pub(crate) fn set_parameter(world: &mut World, entity: Entity, name: &str, value: ParameterValue) -> Result<(), String> {
    let there = world.get_entity(entity).map_err(|_| "there's no such object".to_owned())?;
    let file = match source_of(there.get::<LevelObject>(), there.get::<ObjectComponent>(), there.get::<SpawnedParticles>(), there.get::<LookParticles>()) {
        None => return Err("it isn't particles".into()),
        Some(Source::Own(_)) => return Err("it plays no particle system, only its own settings".into()),
        Some(Source::System(file, _)) => file.to_owned(),
    };
    let system = world.get_resource_or_init::<ParticleSystems>().read(&file)?;
    let Some(declared) = system.parameters.iter().find(|parameter| parameter.name == name) else {
        return Err(format!("{file} has no parameter {name:?}"));
    };
    if !declared.value.same_kind(&value) {
        let kind = |value: &ParameterValue| if matches!(value, ParameterValue::Colour(_)) { "a colour" } else { "a number" };
        return Err(format!("{file}'s parameter {name:?} is {}, not {}", kind(&declared.value), kind(&value)));
    }
    let mut source = source_mut(world, entity).ok_or("it isn't particles")?;
    match source.values.iter_mut().find(|parameter| parameter.name == name) {
        Some(parameter) => parameter.value = value,
        None => source.values.push(UserParameter { name: name.to_owned(), value }),
    }
    Ok(())
}

/// The value of the user parameter `name` of what plays particles at `entity`, as it has
/// it: as game code set it, else as the level set it there (Properties > Particles), else
/// its particle system's default; none if it has no such parameter (or its file isn't
/// read yet). For tools and tests.
pub fn parameter_value(world: &World, entity: Entity, name: &str) -> Option<ParameterValue> {
    let there = world.get_entity(entity).ok()?;
    let Some(Source::System(file, level)) = source_of(there.get::<LevelObject>(), there.get::<ObjectComponent>(), there.get::<SpawnedParticles>(), there.get::<LookParticles>()) else {
        return None;
    };
    let set = there.get::<ParticleSource>().map_or(&[][..], |source| &source.values[..]);
    world.get_resource::<ParticleSystems>()?.get(file)?.value_of_in(name, &[level, set])
}

/// The particle system `file` (in `assets/`) as the engine plays it: read once, again as
/// its file changes in the editor, or as a tool edits it ([`play_edited`]); why not if it
/// can't be read. For tools: Properties shows its user parameters from it.
pub fn read_system(world: &mut World, file: &str) -> Result<Arc<ParticleSystem>, String> {
    world.get_resource_or_init::<ParticleSystems>().read(file)
}

/// What plays the particle system `file` at `at` once, then goes (`auto_destroy`), or
/// stays once done.
fn spawned(file: &str, at: Transform, auto_destroy: bool) -> impl Bundle {
    (
        Name::new("Particle System"),
        SpawnedParticles { system: file.to_owned(), auto_destroy },
        ParticleSource::default(),
        at,
        // Where it is from its first frame.
        GlobalTransform::from(at),
        Visibility::default(),
    )
}

/// Plays `system` wherever the particle system `file` (in `assets/`) plays, from the next
/// frame, until its file changes again: what a tool edits, seen in the level and the
/// tool's picture before it's written. Unreal: the Niagara editor's changes, shown in the
/// level as they're made.
pub fn play_edited(world: &mut World, file: &str, system: &ParticleSystem) {
    world.get_resource_or_init::<ParticleSystems>().set(file, system.clone());
}

/// A mesh of no particles, to be drawn into.
fn empty_mesh() -> Mesh {
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default()).with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, Vec::<[f32; 3]>::new())
}

/// The particles playing at `entity`: a Particles object or component, or a spawned
/// particle system; none for what isn't particles. Its state is made here if it hasn't
/// been yet (in the frame it was made).
pub(crate) fn source_mut(world: &mut World, entity: Entity) -> Option<Mut<'_, ParticleSource>> {
    let there = world.get_entity(entity).ok()?;
    source_of(there.get::<LevelObject>(), there.get::<ObjectComponent>(), there.get::<SpawnedParticles>(), there.get::<LookParticles>())?;
    if there.get::<ParticleSource>().is_none() {
        world.entity_mut(entity).insert(ParticleSource::default());
    }
    world.get_mut::<ParticleSource>(entity)
}

/// How many particles are out at `entity` (a Particles object or component, or a
/// spawned particle system), all its emitters': on the graphics card, as many as may be
/// (those given off less than their longest life ago). For tools and tests.
pub fn particles_out(world: &World, entity: Entity) -> usize {
    let Some(source) = world.get::<ParticleSource>(entity) else { return 0 };
    source.clouds.iter().filter_map(|cloud| world.get::<Cloud>(*cloud)).map(Cloud::out).sum()
}

/// How many particles one emitter of what plays at `entity` has out: the `emitter`th of
/// its particle system's (0 for a Particles object's own settings). For tools and tests.
pub fn particles_out_of(world: &World, entity: Entity, emitter: usize) -> usize {
    let Some(source) = world.get::<ParticleSource>(entity) else { return 0 };
    source.clouds.get(emitter).and_then(|cloud| world.get::<Cloud>(*cloud)).map_or(0, Cloud::out)
}

/// Where the particles out at `entity` are, all its emitters' but those on the graphics
/// card (the processor doesn't know). For tools and tests.
pub fn particle_places(world: &World, entity: Entity) -> Vec<Vec3> {
    let Some(source) = world.get::<ParticleSource>(entity) else { return Vec::new() };
    let clouds = source.clouds.iter().filter_map(|cloud| world.get::<Cloud>(*cloud));
    clouds.flat_map(|cloud| cloud.particles.iter().map(|p| p.at)).collect()
}

/// White, fading out from the middle.
fn soft_dot() -> Image {
    const SIZE: u32 = 32;
    let mut data = Vec::with_capacity((SIZE * SIZE * 4) as usize);
    for y in 0..SIZE {
        for x in 0..SIZE {
            let from_middle = |v: u32| (v as f32 + 0.5) / SIZE as f32 * 2.0 - 1.0;
            let distance = Vec2::new(from_middle(x), from_middle(y)).length();
            let alpha = (1.0 - distance).clamp(0.0, 1.0);
            let alpha = alpha * alpha * (3.0 - 2.0 * alpha);
            data.extend([255, 255, 255, (alpha * 255.0) as u8]);
        }
    }
    let size = Extent3d { width: SIZE, height: SIZE, depth_or_array_layers: 1 };
    let format = TextureFormat::Rgba8UnormSrgb;
    Image::new(size, TextureDimension::D2, data, format, RenderAssetUsages::default())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        level::{spawn_object, LevelObjectData, ObjectComponentData},
        testing::run,
    };

    fn cloud() -> Cloud {
        Cloud { random: 12345, ..Cloud::new(Entity::PLACEHOLDER, 0) }
    }

    const STEP: f32 = 1.0 / 60.0;

    fn steps(cloud: &mut Cloud, settings: &Particles, seconds: f32) {
        (0..(seconds / STEP).round() as usize).for_each(|_| cloud.step(settings, &GlobalTransform::IDENTITY, STEP, true));
    }

    #[test]
    fn as_many_as_the_settings_say() {
        let settings = Particles { rate: 100.0, life: [1.0, 1.0], ..Particles::sparks() };
        let mut cloud = cloud();
        steps(&mut cloud, &settings, 3.0);
        assert!((90..=105).contains(&cloud.particles.len()), "{}", cloud.particles.len());
        let mesh = cloud.draw(&settings, &GlobalTransform::IDENTITY);
        assert_eq!(mesh.count_vertices(), cloud.particles.len() * 4);

        let silly = Particles { rate: 1e9, life: [100.0, 100.0], burst: u32::MAX, ..settings };
        cloud.step(&silly, &GlobalTransform::IDENTITY, 1.0, true);
        assert!(cloud.particles.len() <= MOST);
    }

    #[test]
    fn rain_falls_and_smoke_rises() {
        let middle = |settings: Particles| {
            let mut cloud = cloud();
            steps(&mut cloud, &settings, 1.0);
            cloud.particles.iter().map(|p| p.at.y).sum::<f32>() / cloud.particles.len() as f32
        };
        assert!(middle(Particles::rain()) < -2.0);
        assert!(middle(Particles::smoke()) > 0.1);
    }

    /// A burst as it starts, after its delay; its rate only for its duration; then done
    /// once the last are gone, or again and again if it repeats.
    #[test]
    fn bursts_durations_delays_and_repeats() {
        let once = Particles { rate: 0.0, burst: 20, delay: 0.5, duration: 1.0, life: [0.5, 0.5], ..Particles::sparks() };
        let mut cloud = cloud();
        steps(&mut cloud, &once, 0.4);
        assert!(cloud.particles.is_empty() && !cloud.is_done(&once, true), "waits its delay");
        steps(&mut cloud, &once, 0.2);
        assert_eq!(cloud.particles.len(), 20, "the burst");
        steps(&mut cloud, &once, 0.6);
        assert!(cloud.particles.is_empty() && !cloud.is_done(&once, true), "no second burst, but its duration isn't over");
        steps(&mut cloud, &once, 0.5);
        assert!(cloud.is_done(&once, true), "done: its duration over, nothing out");

        let steady = Particles { rate: 60.0, duration: 0.5, life: [2.0, 2.0], ..Particles::sparks() };
        let mut cloud = super::tests::cloud();
        steps(&mut cloud, &steady, 2.0);
        assert!((28..=32).contains(&cloud.particles.len()), "for half a second only: {}", cloud.particles.len());

        let again = Particles { repeat: true, ..once.clone() };
        let mut cloud = super::tests::cloud();
        steps(&mut cloud, &again, 2.6);
        assert_eq!(cloud.rounds, 3, "a burst a second after its delay");
        assert!(!cloud.is_done(&again, true), "never done");
        assert!(!cloud.particles.is_empty());
        steps(&mut cloud, &again, 1.0);
        let mut off = cloud;
        (0..60).for_each(|_| off.step(&again, &GlobalTransform::IDENTITY, STEP, false));
        assert!(off.is_done(&again, false), "off, and its last gone");
        assert!(Particles::rain().is_steady() && !once.is_steady() && !steady.is_steady());
    }

    /// Size, colour and speed by their keys over a particle's life.
    #[test]
    fn size_colour_and_speed_change_over_a_life() {
        let settings = Particles {
            rate: 0.0,
            burst: 1,
            life: [1.0, 1.0],
            area: [0.0; 3],
            speed: [0.0, 1.0, 0.0],
            spread: 0.0,
            gravity: 0.0,
            drag: 0.0,
            wander: 0.0,
            size_over_life: vec![LifeKey { at: 0.0, value: 0.2 }, LifeKey { at: 0.5, value: 1.0 }, LifeKey { at: 1.0, value: 0.0 }],
            color_over_life: vec![ColorKey { at: 0.0, color: [1.0, 1.0, 1.0, 1.0] }, ColorKey { at: 1.0, color: [1.0, 0.0, 0.0, 0.0] }],
            speed_over_life: vec![LifeKey { at: 0.0, value: 1.0 }, LifeKey { at: 0.5, value: 0.0 }],
            ..Particles::smoke()
        };
        let mut cloud = cloud();
        cloud.step(&settings, &GlobalTransform::IDENTITY, 0.0, true);
        cloud.particles[0].age = 0.0;
        // Half its life in small steps: it slows to a stop on the way.
        (0..500).for_each(|_| cloud.step(&settings, &GlobalTransform::IDENTITY, 0.001, false));
        let p = cloud.particles[0];
        assert!((p.at.y - 0.25).abs() < 0.01, "half of 1 m/s on average over 0.5 s: {}", p.at.y);
        let mesh = cloud.draw(&settings, &Transform::from_xyz(0.0, 0.0, 5.0).looking_at(Vec3::ZERO, Vec3::Y).into());
        let Some(bevy::render::mesh::VertexAttributeValues::Float32x3(corners)) = mesh.attribute(Mesh::ATTRIBUTE_POSITION) else { panic!() };
        let across = Vec3::from(corners[0]).distance(Vec3::from(corners[1]));
        assert!((across - 1.0).abs() < 0.01, "1 m across halfway: {across}");
        let Some(bevy::render::mesh::VertexAttributeValues::Float32x4(colours)) = mesh.attribute(Mesh::ATTRIBUTE_COLOR) else { panic!() };
        let [red, green, _, alpha] = colours[0];
        assert!((red - 1.0).abs() < 1e-4 && (alpha - 0.5).abs() < 0.01 && (green - 0.5).abs() < 0.01, "between white and see-through red, in linear colours: {:?}", colours[0]);
        assert!(cloud.particles[0].age < 1.0);
        (0..600).for_each(|_| cloud.step(&settings, &GlobalTransform::IDENTITY, 0.001, false));
        assert!(cloud.particles.is_empty(), "and dies");
    }

    #[test]
    fn a_component_gives_off_particles_where_it_is() {
        let mut app = crate::testing::test_app_with(60.0, ParticlesPlugin);
        let mut chimney = LevelObjectData::new("Chimney", Transform::from_xyz(0.0, 3.0, 0.0), ObjectKind::Empty);
        let mut smoke = ObjectComponentData::new("Particles", "Smoke").unwrap();
        smoke.kind = ObjectKind::Particles(Particles::smoke());
        smoke.transform = (&Transform::from_xyz(0.0, 1.0, 0.0)).into();
        chimney.components.push(smoke);
        spawn_object(app.world_mut(), &chimney);
        run(&mut app, 0.5);
        let mut clouds = app.world_mut().query::<&Cloud>();
        let cloud = clouds.single(app.world()).expect("one cloud, of the component");
        assert!(!cloud.particles.is_empty());
        let lowest = cloud.particles.iter().map(|p| p.at.y).fold(f32::INFINITY, f32::min);
        assert!(lowest > 3.5, "from the component's place, 1 m over the object's: {lowest}");
    }

    /// A file of two emitters, the second off and given off in a burst.
    const SYSTEM: &str = r#"(emitters: [
        (name: "Smoke", particles: (rate: 30.0, life: (2.0, 2.0))),
        (name: "Sparks", on: false, particles: (rate: 0.0, burst: 10, duration: 0.2, life: (0.3, 0.3))),
    ])"#;

    fn file(name: &str, text: &str) -> String {
        let folder = std::env::temp_dir().join(format!("nos_particles_{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join(name);
        std::fs::write(&path, text).unwrap();
        path.to_string_lossy().into_owned()
    }

    fn clouds_of(app: &mut App, source: Entity) -> Vec<(usize, usize)> {
        let mut clouds = app.world_mut().query::<&Cloud>();
        let mut found: Vec<(usize, usize)> = clouds.iter(app.world()).filter(|c| c.source == source).map(|c| (c.emitter, c.particles.len())).collect();
        found.sort();
        found
    }

    /// A Particles object playing a particle system: a cloud per emitter, an emitter
    /// that's off giving off nothing; the file saved changed, read again in the editor;
    /// its own settings again once it names none.
    #[test]
    fn a_particles_object_plays_a_systems_emitters_and_its_file_changed() {
        let mut app = crate::testing::test_app_watched(60.0, ParticlesPlugin);
        crate::testing::stop(&mut app);
        let path = file("Two.particles.ron", SYSTEM);
        let particles = Particles { system: Some(path.clone()), ..Particles::dust() };
        let object = spawn_object(app.world_mut(), &LevelObjectData::new("Puffs", Transform::IDENTITY, ObjectKind::Particles(particles)));
        run(&mut app, 0.5);
        let clouds = clouds_of(&mut app, object);
        assert_eq!(clouds.len(), 2, "{clouds:?}");
        assert!(clouds[0].1 > 40, "as if there a while, then more: {clouds:?}");
        assert_eq!(clouds[1].1, 0, "the second is off");
        assert_eq!(particles_out(app.world(), object), clouds[0].1);

        // Saved with the second on and a third: read again.
        std::thread::sleep(std::time::Duration::from_millis(20));
        let three = SYSTEM.replace("on: false, ", "").replace("])", r#"(name: "More", particles: (rate: 10.0)),])"#);
        std::fs::write(&path, three).unwrap();
        run(&mut app, 1.2);
        let clouds = clouds_of(&mut app, object);
        assert_eq!(clouds.len(), 3, "{clouds:?}");
        // A broken file plays on as it was.
        std::fs::write(&path, "(emitters: [").unwrap();
        run(&mut app, 1.2);
        assert_eq!(clouds_of(&mut app, object).len(), 3);

        // Its own settings again.
        let mut data = crate::level::object_data(app.world().entity(object)).unwrap();
        let ObjectKind::Particles(particles) = &mut data.kind else { panic!() };
        particles.system = None;
        crate::level::apply_object(app.world_mut(), object, &data);
        run(&mut app, 0.2);
        assert_eq!(clouds_of(&mut app, object).len(), 1, "one, of its own settings");
        // One naming no file plays nothing.
        let none = Particles { system: Some("No Such.particles.ron".into()), ..Particles::dust() };
        let nothing = spawn_object(app.world_mut(), &LevelObjectData::new("None", Transform::IDENTITY, ObjectKind::Particles(none)));
        run(&mut app, 0.2);
        assert!(clouds_of(&mut app, nothing).is_empty());
        assert!(source_mut(app.world_mut(), nothing).is_some_and(|source| !source.inactive), "still particles");
    }

    /// Off and on: nothing new while off, those out dying; started again from its
    /// beginning (its burst); done once every emitter is, and shown again when changed
    /// while editing; all of it starting again as play starts.
    #[test]
    fn activated_deactivated_and_done() {
        let mut app = crate::testing::test_app_with(60.0, ParticlesPlugin);
        crate::testing::stop(&mut app);
        let burst = Particles { rate: 0.0, burst: 15, duration: 0.3, life: [0.4, 0.4], ..Particles::sparks() };
        let object = spawn_object(app.world_mut(), &LevelObjectData::new("Pop", Transform::IDENTITY, ObjectKind::Particles(burst.clone())));
        run(&mut app, 0.15);
        assert_eq!(particles_out(app.world(), object), 15);
        run(&mut app, 0.6);
        assert_eq!(particles_out(app.world(), object), 0);
        assert!(source_mut(app.world_mut(), object).unwrap().inactive, "done");

        // Changed while editing: it plays again.
        let mut data = crate::level::object_data(app.world().entity(object)).unwrap();
        data.kind = ObjectKind::Particles(Particles { burst: 5, ..burst });
        crate::level::apply_object(app.world_mut(), object, &data);
        run(&mut app, 0.1);
        assert_eq!(particles_out(app.world(), object), 5);
        // Started again from its beginning, those out cleared.
        source_mut(app.world_mut(), object).unwrap().activate(true);
        run(&mut app, 0.05);
        assert_eq!(particles_out(app.world(), object), 5);

        let rain = spawn_object(app.world_mut(), &LevelObjectData::new("Rain", Transform::IDENTITY, ObjectKind::Particles(Particles::rain())));
        run(&mut app, 0.1);
        let falling = particles_out(app.world(), rain);
        assert!(falling > 100);
        source_mut(app.world_mut(), rain).unwrap().inactive = true;
        run(&mut app, 0.7);
        assert!(particles_out(app.world(), rain) < falling / 2, "nothing new, those out dying");
        run(&mut app, 0.8);
        assert_eq!(particles_out(app.world(), rain), 0);
        // Play starts: on again, as if there a while.
        app.world_mut().resource_mut::<NextState<EngineMode>>().set(EngineMode::Playing);
        app.update();
        app.update();
        assert!(!source_mut(app.world_mut(), rain).unwrap().inactive);
        assert!(particles_out(app.world(), rain) > 100);
    }

    /// A hidden one goes on unseen: a one-shot is done there too (and isn't drawn).
    #[test]
    fn a_hidden_one_shot_is_done_too() {
        let mut app = crate::testing::test_app_with(60.0, ParticlesPlugin);
        crate::testing::stop(&mut app);
        let burst = Particles { rate: 0.0, burst: 15, duration: 0.3, life: [0.4, 0.4], ..Particles::sparks() };
        let object = spawn_object(app.world_mut(), &LevelObjectData::new("Pop", Transform::IDENTITY, ObjectKind::Particles(burst)));
        app.world_mut().entity_mut(object).insert(Visibility::Hidden);
        run(&mut app, 0.15);
        assert_eq!(particles_out(app.world(), object), 15, "given off unseen");
        let mut clouds = app.world_mut().query::<(&Cloud, &Visibility)>();
        assert!(clouds.iter(app.world()).all(|(_, seen)| *seen == Visibility::Hidden), "not drawn");
        run(&mut app, 0.6);
        assert!(source_mut(app.world_mut(), object).unwrap().inactive, "done, so is_active says no");
    }

    /// Sparks that start a puff where each dies and a flash where each is born: given off
    /// there, by the others' own settings, as often as their chance says; the system done
    /// (a spawned one gone) only once what they started is gone too.
    #[test]
    fn an_emitter_starts_others_where_its_particles_are_born_and_die() {
        let mut app = crate::testing::test_app_with(60.0, ParticlesPlugin);
        crate::testing::stop(&mut app);
        let still = "area: (0.0, 0.0, 0.0), spread: 0.0, wander: 0.0, gravity: 0.0, drag: 0.0";
        let text = format!(
            r#"(emitters: [
            (name: "Sparks", particles: (rate: 0.0, burst: 20, duration: 0.1, life: (0.3, 0.3), speed: (1.0, 0.0, 0.0), {still}),
                starts: [(on: Death, emitter: "Puffs", count: 2), (on: Birth, emitter: "Flash", chance: 0.5)]),
            (name: "Puffs", particles: (rate: 0.0, life: (0.5, 0.5), speed: (0.0, 0.0, 0.0), {still})),
            (name: "Flash", particles: (rate: 0.0, life: (0.1, 0.1), speed: (0.0, 0.0, 0.0), {still})),
            (name: "Off", on: false, particles: (rate: 0.0)),
        ])"#
        );
        let path = file("Starts.particles.ron", &text);
        let made = spawn_system(app.world_mut(), &path, Transform::from_xyz(0.0, 1.0, 0.0), ParticleSpawnOptions::default()).unwrap();
        run(&mut app, 0.05);
        let flashes = particles_out_of(app.world(), made, 2);
        assert!((4..=16).contains(&flashes), "about half the births: {flashes}");
        assert_eq!(particles_out_of(app.world(), made, 1), 0, "none dead yet");
        run(&mut app, 0.3);
        assert_eq!(particles_out_of(app.world(), made, 0), 0, "the sparks dead");
        assert_eq!(particles_out_of(app.world(), made, 1), 40, "two puffs where each died");
        let places = particle_places(app.world(), made);
        assert!(places.iter().all(|at| (at.x - 0.3).abs() < 0.03 && (at.y - 1.0).abs() < 1e-3), "where they died, 0.3 m on: {places:?}");
        assert!(source_mut(app.world_mut(), made).is_some_and(|source| !source.inactive), "on while the puffs are out");
        run(&mut app, 0.6);
        assert!(app.world().get_entity(made).is_err(), "done once they're gone too, and gone");

        // Starting an emitter that's off, or one that isn't there, gives off nothing.
        let off = text.replace(r#"emitter: "Puffs""#, r#"emitter: "Off""#).replace(r#"emitter: "Flash""#, r#"emitter: "No Such""#);
        let path = file("Starts Off.particles.ron", &off);
        let made = spawn_system(app.world_mut(), &path, Transform::IDENTITY, ParticleSpawnOptions::default()).unwrap();
        run(&mut app, 0.5);
        assert_eq!(particle_places(app.world(), made).len(), 0);
    }

    /// Rain on the graphics card: its particles kept there, the processor only counting
    /// what's given off (as if there a while, as on the processor) and telling the card
    /// each frame's step; its quads shared, its material reading them, no shadow; back
    /// on the processor, each of its own again.
    #[test]
    fn particles_on_the_graphics_card_are_counted_and_stepped_there() {
        let mut app = crate::testing::test_app_with(60.0, ParticlesPlugin);
        crate::testing::stop(&mut app);
        let rain = Particles { simulate_on: SimulateOn::GraphicsCard, ..Particles::rain() };
        let object = spawn_object(app.world_mut(), &LevelObjectData::new("Rain", Transform::IDENTITY, ObjectKind::Particles(rain.clone())));
        for _ in 0..3 {
            app.update();
            if !app.world().resource::<gpu::CardSteps>().0.is_empty() {
                break;
            }
        }
        let first = app.world().resource::<gpu::CardSteps>().0.clone();
        assert_eq!(first.len(), 1);
        assert_eq!((first[0].steps[0].counts.z, first[0].steps.len()), (1024, 61), "as if there a while, then this frame's");
        run(&mut app, 0.5);
        let out = particles_out(app.world(), object);
        assert!((430..=520).contains(&out), "500 a second for up to a second: {out}");
        let steps = app.world().resource::<gpu::CardSteps>().0.clone();
        assert_eq!(steps.len(), 1);
        assert_eq!(steps[0].steps.len(), 1, "a step a frame");
        let new = steps[0].steps[0].counts.y;
        assert!((5..=12).contains(&new), "500 a second at 60 frames a second: {new}");
        let mut clouds = app.world_mut().query::<(&Cloud, &Mesh3d, &MeshMaterial3d<NosMaterial>, Has<NotShadowCaster>)>();
        let (cloud, mesh, material, no_shadow) = clouds.single(app.world()).unwrap();
        let card = cloud.card.as_ref().unwrap();
        assert!(cloud.particles.is_empty() && no_shadow);
        assert_eq!(app.world().resource::<Assets<Mesh>>().get(&mesh.0).unwrap().count_vertices(), 1024 * 4, "a quad each");
        assert_eq!(app.world().resource::<Assets<NosMaterial>>().get(&material.0).unwrap().particles, card.buffer);
        assert!(particle_places(app.world(), object).is_empty(), "the processor doesn't know");

        // A second with as much room shares the quads.
        let other = spawn_object(app.world_mut(), &LevelObjectData::new("More Rain", Transform::IDENTITY, ObjectKind::Particles(rain.clone())));
        run(&mut app, 0.1);
        let meshes: Vec<AssetId<Mesh>> = app.world_mut().query::<(&Cloud, &Mesh3d)>().iter(app.world()).map(|(_, mesh)| mesh.0.id()).collect();
        assert_eq!((meshes.len(), meshes[0]), (2, meshes[1]));
        app.world_mut().entity_mut(other).despawn();

        // Back on the processor.
        let mut data = crate::level::object_data(app.world().entity(object)).unwrap();
        data.kind = ObjectKind::Particles(Particles::rain());
        crate::level::apply_object(app.world_mut(), object, &data);
        run(&mut app, 0.2);
        let mut clouds = app.world_mut().query::<(&Cloud, &Mesh3d, &MeshMaterial3d<NosMaterial>, Has<NotShadowCaster>)>();
        let (cloud, mesh, material, no_shadow) = clouds.single(app.world()).unwrap();
        assert!(cloud.card.is_none() && !cloud.particles.is_empty() && !no_shadow);
        assert_eq!(app.world().resource::<Assets<Mesh>>().get(&mesh.0).unwrap().count_vertices(), cloud.particles.len() * 4, "its own mesh again");
        assert_eq!(app.world().resource::<Assets<NosMaterial>>().get(&material.0).unwrap().particles, crate::render::NO_PARTICLES);
        assert!(app.world().resource::<gpu::CardSteps>().0.is_empty());
        assert!(app.world().resource::<gpu::CardQuads>().0.is_empty(), "the quads no one draws with let go of");
    }

    /// A rate raised past its room grows its ring, those out kept and the graphics card
    /// told once what it grew from; lowered, and raised again within it, the ring stays.
    #[test]
    fn the_room_on_the_graphics_card_only_grows() {
        let mut app = crate::testing::test_app_with(60.0, ParticlesPlugin);
        crate::testing::stop(&mut app);
        let rain = Particles { simulate_on: SimulateOn::GraphicsCard, ..Particles::rain() };
        let object = spawn_object(app.world_mut(), &LevelObjectData::new("Rain", Transform::IDENTITY, ObjectKind::Particles(rain.clone())));
        run(&mut app, 0.5);
        let set_rate = |app: &mut App, rate: f32| {
            let mut data = crate::level::object_data(app.world().entity(object)).unwrap();
            data.kind = ObjectKind::Particles(Particles { rate, ..rain.clone() });
            crate::level::apply_object(app.world_mut(), object, &data);
            app.update();
            app.world().resource::<gpu::CardSteps>().0[0].clone()
        };
        let room = |app: &mut App| app.world_mut().query::<&Cloud>().single(app.world()).unwrap().card.as_ref().unwrap().room;
        let (before, buffer) = (particles_out(app.world(), object), app.world_mut().query::<&Cloud>().single(app.world()).unwrap().card.as_ref().unwrap().buffer.id());
        let grown = set_rate(&mut app, 5000.0);
        assert_eq!((room(&mut app), grown.steps[0].counts.z, grown.grown_from), (8192, 8192, Some((buffer, 1024))), "grown, from the ring it had");
        assert_eq!(grown.steps[0].counts.x, 1024, "new ones after those it had");
        assert!(particles_out(app.world(), object) >= before, "those out kept: {before} then {}", particles_out(app.world(), object));
        assert_eq!(app.world().resource::<gpu::CardQuads>().0.keys().collect::<Vec<_>>(), [&8192], "the smaller quads let go of");
        app.update();
        assert!(app.world().resource::<gpu::CardSteps>().0[0].grown_from.is_none(), "told once");
        for rate in [100.0, 4000.0, 100.0] {
            let steps = set_rate(&mut app, rate);
            assert_eq!((steps.steps[0].counts.z, steps.grown_from, room(&mut app)), (8192, None, 8192), "at {rate} a second");
        }
    }

    /// A burst on the graphics card: done once its longest life is over, a spawned one
    /// gone then; its Starts and Collision left out there, and a start of it from the
    /// processor giving off nothing; a reset clears what's out.
    #[test]
    fn a_burst_on_the_graphics_card_is_done_and_starts_nothing() {
        let mut app = crate::testing::test_app_with(60.0, ParticlesPlugin);
        crate::testing::stop(&mut app);
        let still = "area: (0.0, 0.0, 0.0), spread: 0.0, wander: 0.0, gravity: 0.0, drag: 0.0";
        let text = format!(
            r#"(emitters: [
            (name: "Card", particles: (rate: 0.0, burst: 30, duration: 0.2, life: (0.2, 0.4), {still}, simulate_on: GraphicsCard,
                collision: (on: true, response: Die)),
                starts: [(on: Birth, emitter: "Puffs")]),
            (name: "Puffs", particles: (rate: 0.0, life: (0.5, 0.5), {still})),
            (name: "Sparks", particles: (rate: 0.0, burst: 5, duration: 0.2, life: (0.1, 0.1), {still}),
                starts: [(on: Birth, emitter: "Started")]),
            (name: "Started", particles: (rate: 0.0, life: (0.5, 0.5), {still}, simulate_on: GraphicsCard)),
        ])"#
        );
        let path = file("Card.particles.ron", &text);
        let made = spawn_system(app.world_mut(), &path, Transform::IDENTITY, ParticleSpawnOptions::default()).unwrap();
        run(&mut app, 0.05);
        assert_eq!(particles_out_of(app.world(), made, 0), 30, "its burst");
        assert_eq!((particles_out_of(app.world(), made, 1), particles_out_of(app.world(), made, 3)), (0, 0), "nothing started");
        source_mut(app.world_mut(), made).unwrap().activate(true);
        app.update();
        assert_eq!(particles_out_of(app.world(), made, 0), 30, "cleared, and its burst again");
        let steps = app.world().resource::<gpu::CardSteps>().0.clone();
        assert!(steps.iter().any(|run| run.steps.iter().any(|step| step.counts.w == 1)), "told to clear: {steps:?}");
        run(&mut app, 0.3);
        assert_eq!(particles_out_of(app.world(), made, 0), 30, "its longest life isn't over");
        run(&mut app, 0.2);
        assert!(app.world().get_entity(made).is_err(), "done, and gone");
    }

    /// A floor at height 0, as the level's physics would say it's hit.
    fn floor_hit(from: Vec3, to: Vec3) -> Option<(Vec3, Vec3)> {
        (from.y > 0.0 && to.y <= 0.0).then(|| (from.lerp(to, from.y / (from.y - to.y)), Vec3::Y))
    }

    /// Particles that collide: those that die do so where they hit (their Death and Hit
    /// there), those that bounce come off as their bounciness and friction say and come
    /// to rest on it, hits counted only while they come at it; with Collision off they go
    /// through.
    #[test]
    fn particles_that_hit_the_level_die_there_or_bounce_and_come_to_rest() {
        let falling = Particles {
            rate: 0.0,
            burst: 10,
            duration: 0.1,
            life: [5.0, 5.0],
            area: [0.0; 3],
            speed: [1.0, -2.0, 0.0],
            spread: 0.0,
            gravity: 0.0,
            drag: 0.0,
            wander: 0.0,
            collision: ParticleCollision { on: true, response: HitResponse::Die, ..default() },
            ..Particles::sparks()
        };
        let above = GlobalTransform::from_xyz(0.0, 1.0, 0.0);
        let mut cloud = cloud();
        cloud.wants = [false, true, true];
        (0..60).for_each(|_| cloud.step_hitting(&falling, &above, STEP, true, usize::MAX, &mut floor_hit));
        assert!(cloud.particles.is_empty(), "all died on the floor");
        assert_eq!((cloud.hits.len(), cloud.died.len()), (10, 10));
        assert!(cloud.died.iter().all(|at| at.y.abs() < 1e-4 && (at.x - 0.5).abs() < 0.02), "where they hit: {:?}", cloud.died);
        assert!(cloud.hits.iter().all(|(at, normal)| at.y.abs() < 1e-4 && *normal == Vec3::Y));

        let bouncing = Particles { collision: ParticleCollision { on: true, response: HitResponse::Bounce, bounciness: 0.5, friction: 0.0 }, ..falling.clone() };
        let mut cloud = super::tests::cloud();
        cloud.wants = [false, false, true];
        (0..36).for_each(|_| cloud.step_hitting(&bouncing, &above, STEP, true, usize::MAX, &mut floor_hit));
        let p = cloud.particles[0];
        assert!(p.at.y > 0.0 && (p.speed.y - 1.0).abs() < 1e-4 && (p.speed.x - 1.0).abs() < 1e-4, "off at half the speed it hit with, on along it: {p:?}");
        assert_eq!(cloud.hits.len(), 10, "a hit each");
        // With gravity it bounces lower and lower and lies on the floor, no more hits then.
        let heavy = Particles { gravity: 1.0, collision: ParticleCollision { friction: 0.5, ..bouncing.collision.clone() }, ..bouncing.clone() };
        let mut cloud = super::tests::cloud();
        cloud.wants = [false, false, true];
        (0..240).for_each(|_| cloud.step_hitting(&heavy, &above, STEP, true, usize::MAX, &mut floor_hit));
        let hits = cloud.hits.len();
        (0..60).for_each(|_| cloud.step_hitting(&heavy, &above, STEP, true, usize::MAX, &mut floor_hit));
        assert_eq!(cloud.hits.len(), hits, "lying still: no more hits");
        assert!(cloud.particles.iter().all(|p| p.at.y >= 0.0 && p.at.y < 0.01 && p.speed.x.abs() < 0.01), "on the floor, stopped by its friction: {:?}", cloud.particles[0]);

        // One whose life ends in the frame it reaches the floor dies on it, not past it.
        let mut cloud = super::tests::cloud();
        cloud.wants = [false, true, true];
        cloud.particles = vec![Particle { at: Vec3::new(0.0, 0.01, 0.0), speed: Vec3::new(0.0, -2.0, 0.0), age: 0.495, life: 0.5, seed: 0.0 }];
        cloud.step_hitting(&falling, &GlobalTransform::IDENTITY, STEP, false, usize::MAX, &mut floor_hit);
        assert!(cloud.particles.is_empty());
        assert_eq!(cloud.hits.len(), 1, "its hit counts");
        assert!(cloud.died.len() == 1 && cloud.died[0].y.abs() < 1e-4, "on the floor: {:?}", cloud.died);

        let through = Particles { collision: ParticleCollision::default(), ..falling };
        let mut cloud = super::tests::cloud();
        (0..60).for_each(|_| cloud.step_hitting(&through, &above, STEP, true, usize::MAX, &mut floor_hit));
        assert!(cloud.particles.iter().all(|p| p.at.y < -0.5), "off: through it");
    }

    /// With the level's physics: sparks given off inside a lamp falling out of it and dying
    /// on a floor while playing, each hit playing
    /// another particle system there (no more than MOST_PLAYED_A_FRAME a frame and
    /// MOST_PLAYED at once, gone at Stop); nothing is hit while editing.
    #[test]
    fn sparks_die_on_the_levels_floor_and_play_a_system_where_they_hit() {
        let mut app = crate::testing::test_app_with(60.0, ParticlesPlugin);
        crate::level::spawn_object(app.world_mut(), &crate::testing::floor());
        // A lamp they're given off in, which they fall out of.
        let lamp = crate::testing::solid(crate::level::Shape::Cuboid { size: [1.0, 0.2, 1.0] }, Transform::from_xyz(0.0, 2.0, 0.0));
        crate::level::spawn_object(app.world_mut(), &lamp);
        run(&mut app, 0.2);
        let splash = file("Splash.particles.ron", r#"(emitters: [(name: "Bits", particles: (rate: 0.0, burst: 2, duration: 0.1, life: (0.3, 0.3)))])"#);
        let still = "area: (0.0, 0.0, 0.0), spread: 0.0, wander: 0.0, gravity: 0.0, drag: 0.0";
        let text = format!(
            r#"(emitters: [(name: "Sparks", particles: (rate: 0.0, burst: BURST, duration: 0.1, life: (3.0, 3.0), speed: (0.0, -4.0, 0.0), {still},
                collision: (on: true, response: Die)),
                starts: [(on: Hit, system: Some({splash:?}), chance: 1.0)])])"#
        );
        let path = file("Hitting.particles.ron", &text.replace("BURST", "10"));
        let made = spawn_system(app.world_mut(), &path, Transform::from_xyz(0.0, 2.0, 0.0), ParticleSpawnOptions::default()).unwrap();
        let mut lowest = f32::INFINITY;
        for _ in 0..40 {
            app.update();
            lowest = particle_places(app.world(), made).iter().map(|at| at.y).fold(lowest, f32::min);
        }
        assert!(lowest > -0.01, "none through the floor: {lowest}");
        assert_eq!(particles_out(app.world(), made), 0, "all died on it");
        let mut splashes = app.world_mut().query::<(&SpawnedParticles, &Transform)>();
        let splashes: Vec<Transform> = splashes.iter(app.world()).filter(|(p, _)| p.system == splash).map(|(_, at)| *at).collect();
        assert_eq!(splashes.len(), 10, "one where each hit");
        assert!(splashes.iter().all(|at| at.translation.y.abs() < 0.01 && (at.rotation * Vec3::Y).abs_diff_eq(Vec3::Y, 1e-4)), "on the floor, up along it: {splashes:?}");
        run(&mut app, 0.6);
        let mut spawned = app.world_mut().query::<&SpawnedParticles>();
        assert_eq!(spawned.iter(app.world()).count(), 0, "each gone once done");

        // Many at once: a few a frame, and no more than so many at once.
        let many = text.replace("rate: 0.0, burst: BURST, duration: 0.1", "rate: 3000.0, duration: 0.5");
        spawn_system(app.world_mut(), &file("Many Hitting.particles.ron", &many), Transform::from_xyz(0.0, 2.0, 0.0), ParticleSpawnOptions::default()).unwrap();
        let mut most = 0;
        for _ in 0..80 {
            let before = app.world_mut().query::<&PlayedByStart>().iter(app.world()).count();
            app.update();
            let now = app.world_mut().query::<&PlayedByStart>().iter(app.world()).count();
            assert!(now <= before + MOST_PLAYED_A_FRAME && now <= MOST_PLAYED, "{before} then {now}");
            most = most.max(now);
        }
        assert!(most > MOST_PLAYED_A_FRAME, "{most}");
        crate::testing::stop(&mut app);
        app.update();
        assert_eq!(app.world_mut().query::<&PlayedByStart>().iter(app.world()).count(), 0, "gone at Stop");

        // While editing there are no colliders to hit: through the floor.
        let made = spawn_system(app.world_mut(), &file("Editing.particles.ron", &text.replace("BURST", "5")), Transform::from_xyz(0.0, 2.0, 0.0), ParticleSpawnOptions::default()).unwrap();
        run(&mut app, 0.8);
        assert!(particle_places(app.world(), made).iter().all(|at| at.y < -0.5));
    }

    /// Past MOST_RAYS_A_FRAME each emitter has its share by how many it has out, and its
    /// particles have the rays in turn from one frame to the next: none goes without for
    /// good.
    #[test]
    fn rays_are_shared_out_and_every_particle_has_one_in_turn() {
        assert_eq!(ray_share(10, MOST_RAYS_A_FRAME), usize::MAX, "a ray each while there are enough");
        assert_eq!(ray_share(3000, 2 * MOST_RAYS_A_FRAME), MOST_RAYS_A_FRAME * 3000 / (2 * MOST_RAYS_A_FRAME), "by its part of all");
        assert_eq!(ray_share(1, 1_000_000), 1, "one at least");
        let settings = Particles { rate: 0.0, gravity: 0.0, drag: 0.0, wander: 0.0, collision: ParticleCollision { on: true, ..default() }, ..Particles::sparks() };
        let mut cloud = cloud();
        cloud.particles = (0..100).map(|nth| Particle { at: Vec3::new(nth as f32, 1.0, 0.0), speed: Vec3::ZERO, age: 0.0, life: 100.0, seed: 0.0 }).collect();
        let mut asked = vec![0; 100];
        for _ in 0..10 {
            let mut this_frame = 0;
            cloud.step_hitting(&settings, &GlobalTransform::IDENTITY, STEP, false, 30, &mut |from, _| {
                asked[from.x.round() as usize] += 1;
                this_frame += 1;
                None
            });
            assert_eq!(this_frame, 30, "its share a frame");
        }
        assert!(asked.iter().all(|times| *times == 3), "each in turn, as often: {asked:?}");
    }

    /// What starts play goes as what played it starts again from its beginning (a reset,
    /// the tab's Restart), with what that played in turn; those played while editing go as
    /// play starts.
    #[test]
    fn what_starts_played_goes_as_what_played_it_starts_again() {
        let mut app = crate::testing::test_app_with(60.0, ParticlesPlugin);
        crate::testing::stop(&mut app);
        let leaf = file("Leaf.particles.ron", r#"(emitters: [(name: "Smoke", particles: (rate: 2.0))])"#);
        let endless = file("Endless.particles.ron", &format!(r#"(emitters: [(name: "Smoke", particles: (rate: 2.0), starts: [(on: Birth, system: Some({leaf:?}))])])"#));
        let player = file("Player.particles.ron", &format!(r#"(emitters: [(name: "Pops", particles: (rate: 0.0, burst: 3, duration: 0.1, life: (0.1, 0.1)), starts: [(on: Birth, system: Some({endless:?}))])])"#));
        let particles = Particles { system: Some(player), ..Particles::dust() };
        let object = spawn_object(app.world_mut(), &LevelObjectData::new("Player", Transform::IDENTITY, ObjectKind::Particles(particles)));
        run(&mut app, 1.5);
        let played = |app: &mut App| -> Vec<(Entity, Entity)> { app.world_mut().query::<(Entity, &PlayedByStart)>().iter(app.world()).map(|(e, by)| (e, by.by)).collect() };
        let before = played(&mut app);
        let by_it = before.iter().filter(|(_, by)| *by == object).count();
        assert!(by_it == 3 && before.len() > by_it, "three by it, and what those played: {before:?}");
        source_mut(app.world_mut(), object).unwrap().activate(true);
        app.update();
        app.update();
        let after = played(&mut app);
        assert!(after.iter().all(|(e, _)| !before.iter().any(|(old, _)| old == e)), "the old ones gone, theirs too: {before:?} {after:?}");
        assert_eq!(after.iter().filter(|(_, by)| *by == object).count(), 3, "and new ones from its new burst");
        // Play starting: what was played while editing goes.
        app.world_mut().resource_mut::<NextState<EngineMode>>().set(EngineMode::Playing);
        app.update();
        let in_play = played(&mut app);
        assert!(in_play.iter().all(|(e, _)| !after.iter().any(|(old, _)| old == e)), "{after:?} {in_play:?}");
    }

    /// What a tool edits plays at once, its emitters too, until its file changes again.
    #[test]
    fn an_edit_plays_before_its_file_is_written() {
        let mut app = crate::testing::test_app_watched(60.0, ParticlesPlugin);
        crate::testing::stop(&mut app);
        let path = file("Edited.particles.ron", SYSTEM);
        let particles = Particles { system: Some(path.clone()), ..Particles::dust() };
        let object = spawn_object(app.world_mut(), &LevelObjectData::new("Puffs", Transform::IDENTITY, ObjectKind::Particles(particles)));
        run(&mut app, 0.2);
        assert_eq!(clouds_of(&mut app, object).len(), 2);
        let mut edited = ParticleSystem::from_text(SYSTEM).unwrap();
        edited.emitters.push(Emitter { name: "More".into(), ..default() });
        play_edited(app.world_mut(), &path, &edited);
        run(&mut app, 0.2);
        assert_eq!(clouds_of(&mut app, object).len(), 3, "as edited, not as written");
        // Written as edited: read again, the same.
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(&path, SYSTEM).unwrap();
        run(&mut app, 1.2);
        assert_eq!(clouds_of(&mut app, object).len(), 2, "its file changed again: as it says");
    }
}
