//! Level collision, on top of `avian3d`.
//!
//! In Play mode every mesh of a level object gets an exact static collider
//! (a separate, unnamed [`WorldCollider`] entity that follows the mesh), so
//! nothing has to be set up by hand. Leaving Play mode removes them again and
//! pauses the simulation: the editor never pays for physics.
//!
//! Objects with a [`PhysicsProp`] (crates, barrels...) are simulated instead:
//! each gets a [`PropBody`] whose movement is copied to the object, and Stop
//! puts the object back where it was.
//!
//! An object attached to another ([`crate::actor`]) has no body: it goes where that
//! one goes, solid like the rest of the level but not for what carries it
//! ([`Carriers`]). Let go of, it's simulated again if it was set to.
//!
//! The player and skinned meshes are skipped. To query the world use avian's
//! `SpatialQuery`, once [`CollisionReady::is_ready`].

use avian3d::prelude::{
    ActiveCollisionHooks, AngularDamping, AngularVelocity, CoefficientCombine, Collider, ColliderAabb, ColliderDensity, ColliderDisabled,
    CollisionEventsEnabled, CollisionHooks, CollisionStarted, Collisions, ContactPair, ComputeMassProperties3d, ComputedMass, ExternalImpulse,
    Friction, GravityScale, LinearDamping, LinearVelocity, LockedAxes, Physics, PhysicsPlugins, PhysicsSet,
    PhysicsTime, Position, Restitution, RigidBody, Rotation, Sleeping, SweptCcd, TransformInterpolation, TrimeshFlags, WakeUpBody,
};
use bevy::{
    asset::UntypedAssetId,
    ecs::{entity_disabling::Disabled, system::SystemParam},
    platform::collections::HashMap,
    prelude::*,
    render::mesh::{skinning::SkinnedMesh, VertexAttributeValues},
    transform::TransformSystem,
};
use serde::{Deserialize, Serialize};

use crate::{
    actor::{AttachedInPlay, StopSet},
    anim::AnimatedModel,
    bake::StaticGeometry,
    character::Character,
    copies::ModelCopy,
    import::{ModelCollision, ModelImports},
    level::{LevelObject, NoCollision, ObjectKind, Shape},
    player::{PlayerCamera, PlayerController, PlayerViewArm},
    shadows::Effect,
    sound::{self, SoundPlace, SoundSource},
    teleport::ObjectHeld,
    EngineMode,
};

pub struct PhysicsPlugin;

impl Plugin for PhysicsPlugin {
    fn build(&self, app: &mut App) {
        // What collides with what (collision filters) goes with it, wherever physics is.
        app.add_plugins((PhysicsPlugins::default().with_collision_hooks::<Carriers>(), crate::collision::CollisionPlugin))
            .init_resource::<CollisionReady>()
            .init_resource::<NotSimulatingWarned>()
            .init_resource::<StartedContacts>()
            .init_resource::<ToldContacts>()
            .init_resource::<MovedColliders>()
            .init_resource::<CharacterHitsFromPhysics>()
            .add_event::<SolidHit>()
            .add_systems(OnEnter(EngineMode::Playing), start_physics)
            .add_systems(
                FixedPostUpdate,
                (
                    (keep_held_still, remember_velocities).chain().before(PhysicsSet::StepSimulation),
                    hear_contacts.after(PhysicsSet::StepSimulation),
                    wake_beside_moved
                        .after(PhysicsSet::StepSimulation)
                        .run_if(|moved: Res<MovedColliders>| !moved.0.is_empty()),
                )
                    .run_if(in_state(EngineMode::Playing)),
            )
            .add_systems(OnExit(EngineMode::Playing), stop_physics.in_set(StopSet::Cleanup))
            .add_systems(FixedLast, count_physics_steps)
            .add_systems(
                PostUpdate,
                (
                    (move_props, play_hits, end_waiting).before(TransformSystem::TransformPropagate),
                    (
                        follow_sources,
                        check_loaded,
                        build_props,
                        build_again_when_colliding,
                        build_colliders,
                        apply_not_solid,
                        crate::collision::apply_collision_layers,
                    )
                        .chain()
                        .after(TransformSystem::TransformPropagate),
                )
                    .run_if(in_state(EngineMode::Playing)),
            );
        app.world_mut().resource_mut::<Time<Physics>>().pause();
    }
}

/// Collision for one level mesh.
#[derive(Component, Clone, Copy, Debug)]
pub struct WorldCollider {
    pub source: Entity,
}

/// On the collider of a mesh that's solid as its hull or box: the mesh's scale, which is
/// in the shape's points already and not left to the collider's own. (Scaled after, the
/// slanted faces of one that's scaled unevenly look the wrong way.)
#[derive(Component, Clone, Copy, Debug)]
struct ScaleInShape {
    scale: Vec3,
    collision: ModelCollision,
}

/// On every collider: the mesh, prop or character it stands for. Query this with
/// the entity a `SpatialQuery` hit.
#[derive(Component, Clone, Copy, Debug)]
pub struct ColliderOwner(pub Entity);

/// Taken out of collision by game code (`physics.set_collision_enabled(e, false)`), until play
/// stops. On the object's root; all its colliders are turned off.
#[derive(Component, Clone, Copy, Debug)]
pub struct NotSolid;

/// Makes a level object move physically while playing: it falls, tumbles and
/// can be pushed. Goes on the object's root.
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PhysicsProp {
    /// Kilograms.
    pub mass: f32,
    /// 1 is normal, 0 floats, less than 0 rises.
    pub gravity: f32,
    /// 0 is ice, 1 is rubber.
    pub friction: f32,
    /// 0 stays down, 1 bounces back as high as it fell.
    pub bounciness: f32,
    /// How fast moving and spinning slow down by themselves.
    pub drag: f32,
    pub spin_drag: f32,
    /// Directions (of the world) it can't move along or turn around.
    pub lock_move: [bool; 3],
    pub lock_turn: [bool; 3],
    /// Hangs still until something touches it.
    pub waits: bool,
    /// Metres per second when it starts.
    pub start_speed: [f32; 3],
    /// Never goes through thin things, however fast. Costs more.
    pub precise: bool,
    /// Sound file or folder for when it hits something; empty is silent.
    pub hit_sound: String,
}

impl Default for PhysicsProp {
    fn default() -> Self {
        Self {
            mass: 30.0,
            gravity: 1.0,
            friction: 0.5,
            bounciness: 0.0,
            drag: 0.0,
            spin_drag: 0.0,
            lock_move: [false; 3],
            lock_turn: [false; 3],
            waits: false,
            start_speed: [0.0; 3],
            precise: false,
            hit_sound: String::new(),
        }
    }
}

impl PhysicsProp {
    fn locked_axes(&self) -> LockedAxes {
        let mut axes = LockedAxes::new();
        let ([x, y, z], [rx, ry, rz]) = (self.lock_move, self.lock_turn);
        for (locked, lock) in [
            (x, LockedAxes::lock_translation_x as fn(LockedAxes) -> LockedAxes),
            (y, LockedAxes::lock_translation_y),
            (z, LockedAxes::lock_translation_z),
            (rx, LockedAxes::lock_rotation_x),
            (ry, LockedAxes::lock_rotation_y),
            (rz, LockedAxes::lock_rotation_z),
        ] {
            if locked {
                axes = lock(axes);
            }
        }
        axes
    }
}

/// A body with [`PhysicsProp::waits`] that nothing has touched yet.
#[derive(Component)]
struct Waiting {
    gravity: f32,
    start_speed: Vec3,
}

fn end_waiting(
    mut commands: Commands,
    mut bodies: Query<(Entity, &Waiting, &mut LinearVelocity, &mut GravityScale)>,
) {
    for (entity, waiting, mut speed, mut gravity) in &mut bodies {
        if speed.length() > 0.05 {
            gravity.0 = waiting.gravity;
            speed.0 += waiting.start_speed;
            commands.entity(entity).remove::<Waiting>();
        }
    }
}

/// Two solid things that started touching: once per contact, not every step
/// they touch (Unreal's hit events, Unity's
/// `OnCollisionEnter`). Heard here for hit sounds, and given to both objects'
/// classes as `on_hit` (`actor::hits`). Also sent by a character whose own
/// movement was stopped by something it wasn't touching a moment before
/// ([`crate::character`]), with no impulse: it's moved, not pushed.
#[derive(Event, Clone, Copy, Debug, PartialEq)]
pub(crate) struct SolidHit {
    /// The two colliders: a physics object's body, a character's capsule or a
    /// level mesh's collider.
    pub first: Entity,
    pub second: Entity,
    /// Where they touched, in the world.
    pub point: Vec3,
    /// The way `second` pushed `first`: away from its surface, length 1.
    pub normal: Vec3,
    /// How hard, in newton-seconds along `normal`: the push it takes to stop
    /// them going into each other and bounce them apart, from the speed they
    /// met at (`closing speed × (1 + bounciness) × m₁m₂ / (m₁ + m₂)`, with a
    /// wall, floor or character as an endless mass), turning left out.
    pub impulse: f32,
}

/// Steps a new contact may stay near without the two meeting before it doesn't
/// count: things that come close or pass by each other aren't a hit.
const IDLE_STEPS: u32 = 30;

/// How close, in metres, two things must come to have met: avian's contacts
/// start a little before they touch, to stop fast things in time.
const MEET_GAP: f32 = 0.005;

/// A contact that started and whose two things haven't met yet.
struct StartedContact {
    colliders: (Entity, Entity),
    /// Steps it was near without meeting.
    idle: u32,
    hit: SolidHit,
    /// A character's capsule and what hit it, if one of the two is one.
    on_character: Option<(Entity, Entity)>,
}

/// The contacts that started and are waited on to meet.
#[derive(Resource, Default)]
struct StartedContacts(Vec<StartedContact>);

/// Closing speed, in metres per second, under which a new contact with an
/// object already touched through another part is that same contact.
const SLIDE_SPEED: f32 = 0.25;

/// Steps after a hit between two objects in which another of their parts
/// meeting is the same hit.
const TOLD_STEPS: u32 = 3;

/// The pairs of objects told hitting in the last [`TOLD_STEPS`] steps, with
/// the steps left.
#[derive(Resource, Default)]
struct ToldContacts(Vec<((Entity, Entity), u32)>);

/// Characters' capsules and the colliders physics just told hitting them (a
/// thing thrown at one): the character's own movement running into those now
/// is the same hit, not another ([`crate::character`] takes them).
#[derive(Resource, Default)]
pub(crate) struct CharacterHitsFromPhysics(pub Vec<(Entity, Entity)>);

/// A body's velocity as the physics step began: how fast things met, after
/// the step that stopped them.
#[derive(Component, Default)]
struct VelocityBeforeStep(Vec3);

fn remember_velocities(mut bodies: Query<(&mut VelocityBeforeStep, &LinearVelocity)>) {
    for (mut before, now) in &mut bodies {
        before.0 = now.0;
    }
}

/// Where two colliders touch (their deepest point), the normal there (avian's,
/// from the first collider to the second, length 1) and how bouncy the
/// surfaces are together.
fn where_and_which_way(pair: &ContactPair, places: &Query<(&Position, &Rotation)>) -> Option<(Vec3, Vec3, f32)> {
    let points = pair.manifolds.iter().flat_map(|m| m.points.iter().map(move |p| (m, p)));
    let (manifold, deepest) = points.max_by(|(_, p), (_, q)| p.penetration.total_cmp(&q.penetration))?;
    let point = places.get(pair.collider1).map_or(Vec3::ZERO, |(at, turn)| deepest.global_point1(at, turn));
    Some((point, manifold.normal.normalize_or_zero(), manifold.restitution))
}

/// After each physics step: the contacts that started this step, each part of
/// a model on its own but not one slid onto while touching another part of
/// the same object. Each is told as a [`SolidHit`] the step the two meet (at
/// once, or a step later for things caught just before they meet) or push
/// each other, once for two objects whose parts meet a step or two apart;
/// forgotten if they never do.
fn hear_contacts(
    mut started: EventReader<CollisionStarted>,
    collisions: Collisions,
    places: Query<(&Position, &Rotation)>,
    bodies: Query<(&RigidBody, Option<&ComputedMass>, Option<&VelocityBeforeStep>, Option<&LinearVelocity>)>,
    mut contacts: ResMut<StartedContacts>,
    mut hits: EventWriter<SolidHit>,
    mut on_characters: ResMut<CharacterHitsFromPhysics>,
    (owners, parents, objects): (Query<&ColliderOwner>, Query<&ChildOf>, Query<(), With<LevelObject>>),
    mut told: ResMut<ToldContacts>,
) {
    let object = |collider: Entity| {
        let owner = owners.get(collider).map_or(collider, |owner| owner.0);
        object_of(owner, |e| parents.get(e).ok().map(ChildOf::parent), |e| objects.contains(e))
    };
    let started: Vec<(Entity, Entity)> = started.read().map(|CollisionStarted(a, b)| (*a, *b)).collect();
    let new = |x: Entity, y: Entity| started.contains(&(x, y)) || started.contains(&(y, x));
    for &(a, b) in &started {
        let same = |c: &StartedContact| c.colliders == (a, b) || c.colliders == (b, a);
        if contacts.0.iter().any(same) {
            continue;
        }
        let Some(pair) = collisions.get(a, b).filter(|pair| !pair.is_sensor()) else { continue };
        let Some((point, normal, bounciness)) = where_and_which_way(pair, &places) else { continue };
        // How hard: the speed they met at, times the mass they met with.
        let body = |collider: Entity, body: Option<Entity>| {
            let (kind, mass, before, now) = bodies.get(body.unwrap_or(collider)).ok()?;
            let velocity = before.map(|v| v.0).or(now.map(|v| v.0)).unwrap_or(Vec3::ZERO);
            let inverse_mass = match (kind, mass) {
                (RigidBody::Dynamic, Some(mass)) if mass.value() > 0.0 => 1.0 / mass.value(),
                _ => 0.0,
            };
            Some((velocity, inverse_mass, kind.is_kinematic()))
        };
        let (Some((v1, w1, kinematic1)), Some((v2, w2, kinematic2))) =
            (body(pair.collider1, pair.body1), body(pair.collider2, pair.body2))
        else {
            continue;
        };
        let on_character = match (kinematic1, kinematic2) {
            (true, _) => Some((pair.collider1, pair.collider2)),
            (_, true) => Some((pair.collider2, pair.collider1)),
            _ => None,
        };
        let closing = (v1 - v2).dot(normal).max(0.0);
        // Already touching another part of the same object and not moving into
        // this one (a floor's seam slid over, resting across two meshes): the
        // same contact. A wall of the same model, moved into, is a new one.
        let touching_already = |me: Entity, other: Entity| {
            let other = object(other);
            collisions.entities_colliding_with(me).any(|e| !new(me, e) && object(e) == other)
        };
        if closing < SLIDE_SPEED && (touching_already(a, b) || touching_already(b, a)) {
            continue;
        }
        let impulse = if w1 + w2 > 0.0 { closing * (1.0 + bounciness) / (w1 + w2) } else { 0.0 };
        // A character walking into something tells it itself (`crate::character`).
        if on_character.is_some() && impulse <= 0.0 {
            continue;
        }
        let hit = SolidHit { first: pair.collider1, second: pair.collider2, point, normal: -normal, impulse };
        contacts.0.push(StartedContact { colliders: (pair.collider1, pair.collider2), idle: 0, hit, on_character });
    }
    told.0.retain_mut(|(_, steps)| {
        *steps -= 1;
        *steps > 0
    });
    contacts.0.retain_mut(|contact| {
        let (a, b) = contact.colliders;
        let Some(pair) = collisions.get(a, b).filter(|pair| pair.is_touching()) else {
            return false; // went apart without meeting
        };
        let deepest = pair.manifolds.iter().flat_map(|m| m.points.iter()).map(|p| p.penetration).fold(f32::MIN, f32::max);
        // Met, or pushed (resting on each other with a gap the solver keeps).
        if deepest > -MEET_GAP || pair.total_normal_impulse_magnitude() > 0.0 {
            // Where and which way as they meet: when it started, a fast thing
            // could still be a step's travel away.
            if let Some((point, normal, _)) = where_and_which_way(pair, &places) {
                let flip = if pair.collider1 == contact.hit.first { -1.0 } else { 1.0 };
                (contact.hit.point, contact.hit.normal) = (point, normal * flip);
            }
            // Another part of the same two objects was told a moment ago: the
            // same landing (a floor of two meshes, met a step apart).
            let objects = (object(a), object(b));
            let swapped = (objects.1, objects.0);
            if told.0.iter().any(|(pair, _)| *pair == objects || *pair == swapped) {
                return false;
            }
            told.0.push((objects, TOLD_STEPS));
            hits.write(contact.hit);
            on_characters.0.extend(contact.on_character);
            return false;
        }
        contact.idle += 1;
        contact.idle < IDLE_STEPS
    });
}

/// How hard something has to hit to be heard: the metres per second its speed
/// changes by.
const HIT_SPEED: f32 = 1.2;

/// Plays its sound when the body hits something.
#[derive(Component)]
struct HitSound {
    sound: String,
    /// Seconds until it can sound again: it rattles when it lands.
    wait: f32,
}

/// Plays the hit sounds of bodies that hit something hard enough: when their
/// speed changed by [`HIT_SPEED`] or more in the hit (its impulse over their
/// mass). Only real hits: pushes, speeds set by game code and the start of a
/// thrown thing aren't heard.
fn play_hits(
    mut commands: Commands,
    time: Res<Time>,
    mut solid_hits: EventReader<SolidHit>,
    mut bodies: Query<(&mut HitSound, &ComputedMass, &Transform)>,
) {
    for (mut sound, ..) in &mut bodies {
        sound.wait -= time.delta_secs();
    }
    for hit in solid_hits.read() {
        for body in [hit.first, hit.second] {
            let Ok((mut sound, mass, at)) = bodies.get_mut(body) else { continue };
            let change = hit.impulse / mass.value().max(0.01);
            if change < HIT_SPEED || sound.wait > 0.0 {
                continue;
            }
            sound.wait = 0.15;
            let volume = (change / 6.0).clamp(0.15, 1.0);
            let source = SoundSource { volume, vary_pitch: 0.1, ..SoundSource::once(sound.sound.clone()) };
            let at = at.translation;
            commands.queue(move |world: &mut World| {
                sound::play(world, source, SoundPlace::At(at));
            });
        }
    }
}

/// The simulated body of a [`PhysicsProp`], a separate entity.
#[derive(Component, Clone, Copy, Debug)]
pub struct PropBody {
    pub source: Entity,
    /// Where the object was when play started.
    pub start: Transform,
    /// The object's scale its shape was made with.
    pub(crate) scale: Vec3,
}

/// On an object whose body is still to be made: again, as it was given another
/// size, or at first, as it was put somewhere standing still ([`crate::teleport`]).
/// What the body goes on with.
#[derive(Component, Clone, Copy, Debug)]
pub(crate) struct NewBody {
    start: Transform,
    /// It still hangs until something touches it ([`PhysicsProp::waits`]).
    waits: bool,
    velocity: Vec3,
    spin: Vec3,
}

/// Has the body of `object` made again, for the size the object has now, if its
/// shape was made for another. Not for a size of nothing, which has no shape.
pub(crate) fn fit_body(world: &mut World, object: Entity) {
    let Ok(of) = world.get_entity(object) else { return };
    let (Some(&PropState::Simulated(body)), Some(scale), true) =
        (of.get::<PropState>(), of.get::<Transform>().map(|t| t.scale), of.contains::<PhysicsProp>() && !of.contains::<ChildOf>())
    else {
        return;
    };
    let Ok(old) = world.get_entity(body) else { return };
    let Some(prop) = old.get::<PropBody>().copied() else { return };
    let same = prop.scale.abs_diff_eq(scale, 1e-4 * scale.abs().max_element());
    if same || scale.abs().min_element() < 1e-3 {
        return;
    }
    let new = NewBody {
        start: prop.start,
        waits: old.contains::<Waiting>(),
        velocity: old.get::<LinearVelocity>().map_or(Vec3::ZERO, |v| v.0),
        spin: old.get::<AngularVelocity>().map_or(Vec3::ZERO, |v| v.0),
    };
    world.despawn(body);
    world.entity_mut(object).remove::<PropState>().insert(new);
}

/// `object`, which was at `from`, was put somewhere while its body is still to be
/// made (it got another size this frame, or its meshes are loading): what the body
/// starts with. Nothing for one that has its body, or gets none.
pub(crate) fn put_before_its_body(world: &mut World, object: Entity, from: Transform, keep_velocity: bool) {
    let Ok(mut of) = world.get_entity_mut(object) else { return };
    if !of.contains::<PhysicsProp>() || of.contains::<PropState>() || of.contains::<ChildOf>() {
        return;
    }
    let Some(prop) = of.get::<PhysicsProp>() else { return };
    let first = NewBody { start: from, waits: prop.waits, velocity: prop.start_speed.into(), spin: Vec3::ZERO };
    let mut new = of.get::<NewBody>().copied().unwrap_or(first);
    if !keep_velocity {
        (new.velocity, new.spin) = (Vec3::ZERO, Vec3::ZERO);
        of.remove::<EarlyPushes>();
    }
    of.insert(new);
}

/// An object game code turned its physics off for
/// (`physics.set_simulating(e, false)`): what it had, for when it's on again.
#[derive(Component, Clone, Debug)]
pub(crate) struct PhysicsOff {
    prop: PhysicsProp,
    body: NewBody,
}

/// On an object whose physics was turned on or off, or that was attached, while
/// playing: its colliders are made again where it already was solid, so nothing
/// waits for them ([`CollisionReady`]).
#[derive(Component)]
pub(crate) struct PhysicsSwitched;

/// Takes away the body physics moves `object` by, if it has one: it stays where it
/// is, solid like the rest of the level, and what's pushing it is forgotten. Gives
/// what a body made for it later goes on with, from standing still. `None` for one
/// that isn't set to simulate physics.
fn take_body(world: &mut World, object: Entity) -> Option<NewBody> {
    let of = world.get_entity(object).ok()?;
    let waits = of.get::<PhysicsProp>()?.waits;
    let now = of.get::<Transform>().copied().unwrap_or_default();
    let body = match of.get::<PropState>() {
        Some(PropState::Simulated(body)) => Some(*body),
        _ => None,
    };
    let mut left = of.get::<NewBody>().copied().unwrap_or(NewBody {
        start: now,
        waits,
        velocity: Vec3::ZERO,
        spin: Vec3::ZERO,
    });
    if let Some((body, old)) = body.and_then(|body| Some((body, world.get_entity(body).ok()?))) {
        left.waits = old.contains::<Waiting>();
        if let Some(prop) = old.get::<PropBody>() {
            left.start = prop.start;
        }
        world.despawn(body);
        for part in own_parts(world, object) {
            world.entity_mut(part).remove::<ColliderBuilt>();
        }
    }
    (left.velocity, left.spin) = (Vec3::ZERO, Vec3::ZERO);
    let mut of = world.entity_mut(object);
    of.remove::<(NewBody, EarlyPushes)>().insert(PhysicsSwitched);
    if body.is_some() {
        of.remove::<PropState>();
    }
    Some(left)
}

/// `object` is being attached to another: physics doesn't move it until it's let go
/// of ([`let_go`]). Before its `Transform` is from that other.
pub(crate) fn take_along(world: &mut World, object: Entity) {
    if let Some(mut body) = take_body(world, object) {
        body.waits = false; // touched, if it hung until then
        world.entity_mut(object).insert(body);
    }
}

/// Why physics can't be turned on for an object.
pub(crate) enum NoPhysics {
    Gone,
    /// With why, for the log.
    Never(&'static str),
}

/// Whether physics can be turned on for `object` ([`set_simulating`]); it can if it's
/// on already.
pub(crate) fn can_simulate(world: &World, object: Entity) -> Result<(), NoPhysics> {
    let of = world.get_entity(object).ok().filter(|o| !o.contains::<Disabled>()).ok_or(NoPhysics::Gone)?;
    if of.contains::<PhysicsProp>() {
        return Ok(());
    }
    if of.contains::<Character>() {
        return Err(NoPhysics::Never("a character, which walks by its own movement"));
    }
    if of.contains::<StaticGeometry>() {
        return Err(NoPhysics::Never("Static: its baked light would stay behind (Properties > Mobility > Movable)"));
    }
    let shaped = |o: &LevelObject| matches!(o.0, ObjectKind::Primitive { .. } | ObjectKind::Model { .. } | ObjectKind::Tv { .. });
    if !of.get::<LevelObject>().is_some_and(shaped) {
        return Err(NoPhysics::Never("no shape or model, so it has no body"));
    }
    Ok(())
}

/// Turns physics on or off for `object`: see `physics.set_simulating`. To turn it on it
/// can't be attached to anything.
pub(crate) fn set_simulating(world: &mut World, object: Entity, on: bool) -> Result<(), NoPhysics> {
    let of = world.get_entity(object).ok().filter(|o| !o.contains::<Disabled>()).ok_or(NoPhysics::Gone)?;
    if on == of.contains::<PhysicsProp>() {
        return Ok(());
    }
    if !on {
        let Some(body) = take_body(world, object) else { return Ok(()) };
        let mut of = world.entity_mut(object);
        of.remove::<PropState>();
        if let Some(prop) = of.take::<PhysicsProp>() {
            of.insert(PhysicsOff { prop, body });
        }
        return Ok(());
    }
    can_simulate(world, object)?;
    let now = of.get::<Transform>().copied().unwrap_or_default();
    let mut of = world.entity_mut(object);
    let (prop, body) = match of.take::<PhysicsOff>() {
        Some(off) => (off.prop, off.body),
        None => {
            let prop = PhysicsProp::default();
            let body = NewBody { start: now, waits: prop.waits, velocity: Vec3::ZERO, spin: Vec3::ZERO };
            (prop, body)
        }
    };
    of.insert((prop, body, PhysicsSwitched));
    Ok(())
}

/// What a tool holds ([`crate::teleport`]) stands still, whatever game code gives it.
fn keep_held_still(held: Query<&PropState, With<ObjectHeld>>, mut bodies: Query<(&mut LinearVelocity, &mut AngularVelocity)>) {
    for state in &held {
        let PropState::Simulated(body) = state else { continue };
        if let Ok((mut velocity, mut spin)) = bodies.get_mut(*body) {
            velocity.set_if_neq(LinearVelocity::ZERO);
            spin.set_if_neq(AngularVelocity::ZERO);
        }
    }
}

/// The level's colliders that were moved since the last physics step: each once,
/// as there's none for as long as the game is paused.
#[derive(Resource, Default)]
struct MovedColliders(std::collections::HashSet<Entity>);

/// What sleeps where one of the level's colliders was moved to wakes up, to be
/// pushed out of it: physics only looks at what's awake for new contacts. (What
/// slept on it where it was wakes by itself, as their contact ends.) Not for one
/// that's turned off.
fn wake_beside_moved(
    mut commands: Commands,
    mut moved: ResMut<MovedColliders>,
    places: Query<&ColliderAabb, Without<ColliderDisabled>>,
    asleep: Query<(Entity, &ColliderAabb), With<Sleeping>>,
) {
    for collider in moved.0.drain() {
        let Ok(now) = places.get(collider) else { continue };
        for (body, _) in asleep.iter().filter(|(_, aabb)| aabb.intersects(now)) {
            commands.queue(WakeUpBody(body));
        }
    }
}

/// Impulses and velocities game code gave a [`PhysicsProp`] object before its
/// body was made (its meshes still loading, or it was spawned this frame):
/// given to the body as it starts. Forces given then are lost, as they only
/// last a frame.
#[derive(Component, Default, Debug)]
pub(crate) struct EarlyPushes {
    /// Newton-seconds, each at a point of the world or at the middle.
    pub impulses: Vec<(Vec3, Option<Vec3>)>,
    /// Metres per second, added to its speed.
    pub speed_change: Vec3,
    /// Its speed instead of `start_speed`.
    pub velocity: Option<Vec3>,
}

/// The objects game code was warned about pushing this play, though they don't
/// simulate physics: each once, so a force given every frame doesn't fill the log.
#[derive(Resource, Default)]
pub(crate) struct NotSimulatingWarned(pub std::collections::HashSet<Entity>);

/// On meshes that need no more attention: they got a collider, or never will.
#[derive(Component)]
pub(crate) struct ColliderBuilt;

/// On [`PhysicsProp`] objects once their meshes are loaded.
#[derive(Component, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PropState {
    /// Moved by its [`PropBody`], this entity.
    Simulated(Entity),
    /// Can't be simulated (flat, so no volume): stays solid like the rest of
    /// the level.
    Solid,
}

/// Whether the level can be walked on yet. Counts physics steps since colliders were last added. New colliders can only be
/// hit after a step, and models may still be loading when play starts, so wait
/// for this before letting things fall.
#[derive(Resource, Default, Debug)]
pub struct CollisionReady {
    /// Everything in the level has loaded since Play started (or took longer
    /// than [`MAX_LOADING_SECONDS`]).
    loaded: bool,
    waited: f32,
    steps: u32,
}

impl CollisionReady {
    pub fn is_ready(&self) -> bool {
        self.loaded && self.steps >= 2
    }
}

/// Play anyway after this long, in case something never loads.
const MAX_LOADING_SECONDS: f32 = 10.0;

fn start_physics(
    mut time: ResMut<Time<Physics>>,
    mut ready: ResMut<CollisionReady>,
    mut warned: ResMut<NotSimulatingWarned>,
) {
    time.unpause();
    *ready = CollisionReady::default();
    warned.0.clear();
}

fn stop_physics(
    mut commands: Commands,
    mut time: ResMut<Time<Physics>>,
    colliders: Query<Entity, Or<(With<WorldCollider>, With<PropBody>)>>,
    props: Query<&PropBody>,
    mut transforms: Query<&mut Transform>,
    built: Query<Entity, Or<(With<ColliderBuilt>, With<PropState>, With<EarlyPushes>, With<NewBody>, With<ObjectHeld>, With<PhysicsOff>, With<PhysicsSwitched>)>>,
    not_solid: Query<Entity, With<NotSolid>>,
    mut contacts: ResMut<StartedContacts>,
    mut on_characters: ResMut<CharacterHitsFromPhysics>,
    (mut told, mut moved): (ResMut<ToldContacts>, ResMut<MovedColliders>),
) {
    time.pause();
    moved.0.clear();
    contacts.0.clear();
    told.0.clear();
    on_characters.0.clear();
    for e in &not_solid {
        commands.entity(e).remove::<NotSolid>();
    }
    for prop in &props {
        if let Ok(mut transform) = transforms.get_mut(prop.source) {
            *transform = prop.start;
        }
    }
    for e in &colliders {
        commands.entity(e).despawn();
    }
    for e in &built {
        commands.entity(e).remove::<(ColliderBuilt, PropState, EarlyPushes, NewBody, ObjectHeld, PhysicsOff, PhysicsSwitched)>();
    }
}

fn count_physics_steps(mut ready: ResMut<CollisionReady>) {
    ready.steps = ready.steps.saturating_add(1);
}

/// Holds [`CollisionReady`] back until the level's models have appeared.
fn check_loaded(
    mut ready: ResMut<CollisionReady>,
    time: Res<Time>,
    server: Res<AssetServer>,
    objects: Query<(&LevelObject, Option<&Children>, Option<&SceneRoot>, Option<&AnimatedModel>)>,
    is_object: Query<(), With<LevelObject>>,
) {
    if ready.loaded {
        return;
    }
    let failed = |id: UntypedAssetId| server.get_load_state(id).is_some_and(|s| s.is_failed());
    let loading = objects.iter().any(|(object, children, scene, animated)| {
        matches!(object.0, ObjectKind::Model { .. })
            // A model's meshes are its children, spawned once it's loaded.
            && !has_parts(children, |e| is_object.contains(e))
            && !scene.is_some_and(|s| failed(s.0.id().untyped()))
            && !animated.is_some_and(|a| failed(a.gltf.id().untyped()))
    });
    ready.waited += time.delta_secs();
    if !loading || ready.waited > MAX_LOADING_SECONDS {
        if loading {
            warn!("Some models are still loading; playing without them");
        }
        ready.loaded = true;
        ready.steps = 0;
    }
}

/// Which meshes have colliders in play: those of the level's objects, but not the
/// body of a character (it has a capsule), what's moved by bones, what's only an
/// effect, what collides with nothing (its collision filter: [`NoCollision`], or its
/// model's file's), and grass. What blocks what is the colliders' layers
/// ([`crate::collision`]).
/// What physics moves has a body of its own shape instead of its meshes'.
#[derive(SystemParam)]
pub(crate) struct SolidMeshes<'w, 's> {
    parents: Query<'w, 's, &'static ChildOf>,
    objects: Query<'w, 's, (), With<LevelObject>>,
    solid: Query<'w, 's, &'static LevelObject, (Without<Character>, Without<NoCollision>)>,
    left_out: Query<'w, 's, (), Or<(With<SkinnedMesh>, With<Effect>)>>,
    copies: Query<'w, 's, &'static ModelCopy>,
    files: Option<Res<'w, ModelImports>>,
    filters: Query<'w, 's, &'static crate::collision::ResolvedCollision>,
}

impl SolidMeshes<'_, '_> {
    /// The object `mesh` is a part of.
    pub(crate) fn object(&self, mesh: Entity) -> Entity {
        object_of(mesh, |e| self.parents.get(e).ok().map(ChildOf::parent), |e| self.objects.contains(e))
    }

    /// What `mesh` is solid as to a character: as [`Self::shape`], but none if its
    /// object's collision filter doesn't block characters (they walk through it).
    pub(crate) fn shape_for_characters(&self, mesh: Entity) -> ModelCollision {
        let blocks = self.filters.get(self.object(mesh)).map_or(true, |filter| {
            filter.response_to(crate::collision::CHARACTER_LAYER) == crate::collision::CollisionResponse::Block
        });
        if blocks { self.shape(mesh) } else { ModelCollision::None }
    }

    /// What `mesh` is solid as.
    pub(crate) fn shape(&self, mesh: Entity) -> ModelCollision {
        let Ok(object) = self.solid.get(self.object(mesh)) else { return ModelCollision::None };
        // Grass is walked through.
        if self.left_out.contains(mesh) || self.copies.get(mesh).is_ok_and(|copy| !copy.solid) {
            return ModelCollision::None;
        }
        collision_of(object, self.files.as_deref())
    }
}

/// What an object's model is solid as, as its file's import settings say; what's drawn
/// for everything else.
fn collision_of(object: &LevelObject, files: Option<&ModelImports>) -> ModelCollision {
    match (&object.0, files) {
        (ObjectKind::Model { path, .. }, Some(files)) => files.of(path).collision,
        _ => default(),
    }
}

fn corners_of(mesh: &Mesh) -> Option<&Vec<[f32; 3]>> {
    match mesh.attribute(Mesh::ATTRIBUTE_POSITION) {
        Some(VertexAttributeValues::Float32x3(corners)) => Some(corners),
        _ => None,
    }
}

/// The points whose [`Collider::convex_hull`] a part is solid as, in the mesh's own
/// place: its corners, or for a [`Box`](ModelCollision::Box) that box's. A box is never
/// quite flat, or a floor would be no shape at all.
fn hull_points(mesh: &Mesh, collision: ModelCollision) -> Option<Vec<Vec3>> {
    let corners = corners_of(mesh)?.iter().map(|corner| Vec3::from_array(*corner)).filter(|corner| corner.is_finite());
    if collision != ModelCollision::Box {
        return Some(corners.collect());
    }
    let (low, high) = corners.fold((Vec3::INFINITY, Vec3::NEG_INFINITY), |(low, high), at| (low.min(at), high.max(at)));
    let half = ((high - low) * 0.5).max(Vec3::splat(THINNEST_BOX * 0.5));
    let middle = (low + high) * 0.5;
    let sign = |bit: usize, i: usize| if i & bit == 0 { -1.0 } else { 1.0 };
    middle.is_finite().then(|| (0..8).map(|i| middle + half * Vec3::new(sign(1, i), sign(2, i), sign(4, i))).collect())
}

/// The shape of [`hull_points`], wherever they were put; `None` if they have none. (Not
/// `Collider::convex_hull`, which panics then.)
fn hull_of(points: Vec<Vec3>, collision: ModelCollision) -> Option<Collider> {
    if collision == ModelCollision::Box {
        // Its sides are known. (The hull of a thin one isn't found.)
        const SIDES: [[u32; 4]; 6] = [[0, 4, 6, 2], [1, 3, 7, 5], [0, 1, 5, 4], [2, 6, 7, 3], [0, 2, 3, 1], [4, 5, 7, 6]];
        let triangles = SIDES.iter().flat_map(|[a, b, c, d]| [[*a, *b, *c], [*a, *c, *d]]).collect();
        let [x, y, z] = [1, 2, 4].map(|corner| points[corner] - points[0]);
        return convex(points, triangles, x.cross(y).dot(z) < 0.0);
    }
    let points: Vec<_> = points.into_iter().map(Into::into).collect();
    let (corners, triangles) = avian3d::parry::transformation::try_convex_hull(&points).ok()?;
    convex(corners.into_iter().map(Into::into).collect(), triangles, false)
}

/// A convex shape of its corners and the triangles between them, turned over if it's
/// `mirrored`.
fn convex(corners: Vec<Vec3>, mut triangles: Vec<[u32; 3]>, mirrored: bool) -> Option<Collider> {
    use avian3d::parry::shape::{ConvexPolyhedron, SharedShape};
    if mirrored {
        triangles.iter_mut().for_each(|triangle| triangle.swap(1, 2));
    }
    let corners = corners.into_iter().map(Into::into).collect();
    Some(SharedShape::new(ConvexPolyhedron::from_convex_mesh(corners, &triangles)?).into())
}

/// How thick a box around something flat is, in metres.
const THINNEST_BOX: f32 = 0.002;

/// The hull or box a part is solid as if its file says so, with `scale` in its points.
/// `None` for something flat, which has no hull: that's solid as it's drawn.
fn hull_shape(mesh: &Mesh, collision: ModelCollision, scale: Vec3) -> Option<Collider> {
    if !matches!(collision, ModelCollision::Hull | ModelCollision::Box) {
        return None;
    }
    let points = hull_points(mesh, collision)?.into_iter().map(|point| point * scale).collect();
    hull_of(points, collision).filter(|hull| hull.mass(1.0) > 0.0)
}

/// The corners, three by three, of the hull or box a part is solid as, in the mesh's own
/// place, for tools ([`triangles_near`]); `None` for one solid as it's drawn.
pub(crate) fn simple_triangles(mesh: &Mesh, collision: ModelCollision) -> Option<Vec<Vec3>> {
    let shape = hull_shape(mesh, collision, Vec3::ONE)?;
    let (corners, triangles) = shape.shape().as_convex_polyhedron()?.to_trimesh();
    Some(triangles.iter().flatten().map(|i| Vec3::from(corners[*i as usize])).collect())
}

/// Whether a mesh has a shape in play (`build_colliders`): it has a triangle list.
pub(crate) fn has_shape(mesh: &Mesh) -> bool {
    mesh.indices().is_some() && matches!(mesh.attribute(Mesh::ATTRIBUTE_POSITION), Some(VertexAttributeValues::Float32x3(_)))
}

/// The corners, three by three, of that shape where it's solid as it's drawn, in the
/// mesh's own place, for tools.
pub(crate) fn triangles_of(mesh: &Mesh) -> Option<Vec<Vec3>> {
    let (indices, corners) = (mesh.indices().filter(|_| has_shape(mesh))?, corners_of(mesh)?);
    Some(indices.iter().filter_map(|i| corners.get(i).map(|corner| Vec3::from(*corner))).collect())
}

/// Adds the corners, three by three, of the triangles of that shape that are in or
/// near the box, where they are in the world: for tools to ask about while editing,
/// when there are no colliders. Not those with no area: nothing can be told about
/// what's nearest to one.
pub(crate) fn triangles_near(mesh: &Mesh, at: &GlobalTransform, (middle, half): (Vec3, Vec3), found: &mut Vec<Vec3>) {
    let (Some(indices), Some(corners)) = (mesh.indices(), corners_of(mesh)) else { return };
    let at = at.compute_transform(); // as the colliders are put (but for a negative scale)
    let corners: Vec<Vec3> = corners.iter().map(|corner| at.transform_point(Vec3::from(*corner))).collect();
    let mut indices = indices.iter();
    while let (Some(a), Some(b), Some(c)) = (indices.next(), indices.next(), indices.next()) {
        let (Some(&a), Some(&b), Some(&c)) = (corners.get(a), corners.get(b), corners.get(c)) else { continue };
        add_if_near([a, b, c], (middle, half), found);
    }
}

/// Adds a triangle (in the world) if it's in or near the box.
pub(crate) fn add_if_near([a, b, c]: [Vec3; 3], (middle, half): (Vec3, Vec3), found: &mut Vec<Vec3>) {
    // (False too where a number isn't one.)
    let (low, high) = (a.min(b).min(c), a.max(b).max(c));
    let has_area = (b - a).cross(c - a).length_squared() > 1e-18;
    if has_area && low.cmple(middle + half).all() && high.cmpge(middle - half).all() && (a + b + c).is_finite() {
        found.extend([a, b, c]);
    }
}

#[allow(clippy::type_complexity)]
fn build_colliders(
    mut commands: Commands,
    mut ready: ResMut<CollisionReady>,
    meshes: Res<Assets<Mesh>>,
    new: Query<
        (Entity, &Mesh3d, &GlobalTransform, Option<&ModelCopy>),
        (Without<ColliderBuilt>, Without<SkinnedMesh>, Without<Effect>),
    >,
    solid: SolidMeshes,
    props: Query<(Option<&PropState>, Has<ChildOf>), With<PhysicsProp>>,
    switched: Query<(), With<PhysicsSwitched>>,
) {
    // Copies of a mesh have one shape together.
    let mut of_copies: HashMap<AssetId<Mesh>, Option<Collider>> = HashMap::default();
    let mut hulls_of_copies: HashMap<(AssetId<Mesh>, [u32; 3]), Option<Collider>> = HashMap::default();
    for (source, mesh, global, copy) in &new {
        let object = solid.object(source);
        let prop = props.get(object);
        // (An attached one gets no body.)
        if prop == Ok((None, false)) {
            continue; // `build_props` hasn't decided yet
        }
        let shape = solid.shape(source);
        if matches!(prop, Ok((Some(PropState::Simulated(_)), _))) || shape == ModelCollision::None {
            commands.entity(source).insert(ColliderBuilt);
            continue;
        }
        // Still loading: try again next frame.
        let id = mesh.0.id();
        let Some(mesh) = meshes.get(id) else {
            continue;
        };
        commands.entity(source).insert(ColliderBuilt);
        let mut at = global.compute_transform();
        let build = || hull_shape(mesh, shape, at.scale);
        let hull = match copy {
            Some(_) => hulls_of_copies.entry((id, at.scale.to_array().map(f32::to_bits))).or_insert_with(build).clone(),
            None => build(),
        };
        let scale_in_shape = hull.is_some().then(|| ScaleInShape { scale: std::mem::replace(&mut at.scale, Vec3::ONE), collision: shape });
        // Without this flag, sliding props trip over the seams between triangles.
        let build = || Collider::trimesh_from_mesh_with_config(mesh, TrimeshFlags::FIX_INTERNAL_EDGES);
        let collider = hull.or_else(|| match copy {
            Some(_) => of_copies.entry(id).or_insert_with(build).clone(),
            None => build(),
        });
        let Some(collider) = collider else {
            warn!("No collision for {source}: its mesh isn't a triangle list");
            continue;
        };
        let mut body = commands.spawn((
            WorldCollider { source },
            ColliderOwner(source),
            RigidBody::Static,
            collider,
            // Asked about what it's attached to ([`Carriers`]).
            ActiveCollisionHooks::all(),
            at,
        ));
        if let Some(scale) = scale_in_shape {
            body.insert(scale);
        }
        if !switched.contains(object) {
            ready.steps = 0;
        }
    }
}

/// An object that collides with something again (its collision filter was No
/// Collision while playing) gets colliders for its meshes.
fn build_again_when_colliding(
    mut commands: Commands,
    mut colliding: RemovedComponents<NoCollision>,
    children: Query<&Children>,
    objects: Query<(), With<LevelObject>>,
    built: Query<(), With<ColliderBuilt>>,
) {
    for object in colliding.read() {
        if !objects.contains(object) {
            continue; // removed with its object
        }
        for part in parts_of(object, |e| children.get(e).map(|c| c.to_vec()).unwrap_or_default(), |e| objects.contains(e)) {
            if built.contains(part) {
                commands.entity(part).remove::<ColliderBuilt>();
            }
        }
    }
}

/// Turns colliders off while their object is [`NotSolid`], and on again after.
#[allow(clippy::type_complexity)]
fn apply_not_solid(
    mut commands: Commands,
    added: Query<(), Added<NotSolid>>,
    mut removed: RemovedComponents<NotSolid>,
    new: Query<(), Added<ColliderOwner>>,
    colliders: Query<(Entity, &ColliderOwner, Has<ColliderDisabled>)>,
    parents: Query<&ChildOf>,
    objects: Query<(), With<LevelObject>>,
    not_solid: Query<(), With<NotSolid>>,
) {
    let was_removed = removed.read().count() > 0;
    if added.is_empty() && !was_removed && new.is_empty() {
        return;
    }
    for (collider, owner, disabled) in &colliders {
        let object = object_of(owner.0, |e| parents.get(e).ok().map(ChildOf::parent), |e| objects.contains(e));
        let off = not_solid.contains(object);
        match (off, disabled) {
            (true, false) => {
                commands.entity(collider).insert(ColliderDisabled);
            }
            (false, true) => {
                commands.entity(collider).remove::<ColliderDisabled>();
            }
            _ => {}
        }
    }
}

/// The level object a mesh or collider owner is part of: the nearest one going
/// up, so an object attached to another is still itself. Its root if there's none.
pub(crate) fn object_of(
    mut entity: Entity,
    parent: impl Fn(Entity) -> Option<Entity>,
    is_object: impl Fn(Entity) -> bool,
) -> Entity {
    loop {
        if is_object(entity) {
            return entity;
        }
        match parent(entity) {
            Some(up) => entity = up,
            None => return entity,
        }
    }
}

/// `object` and the parts of it, such as a model's meshes and bones, without the
/// objects attached to it and theirs.
pub(crate) fn parts_of(object: Entity, children: impl Fn(Entity) -> Vec<Entity>, is_object: impl Fn(Entity) -> bool) -> Vec<Entity> {
    let mut parts = vec![object];
    let mut next = 0;
    while let Some(&part) = parts.get(next) {
        parts.extend(children(part).into_iter().filter(|e| !is_object(*e)));
        next += 1;
    }
    parts
}

/// Whether an object with these children has parts of its own: a model has none until
/// it's loaded, though something may be attached to it already.
pub(crate) fn has_parts(children: Option<&Children>, is_object: impl Fn(Entity) -> bool) -> bool {
    children.is_some_and(|c| c.iter().any(|e| !is_object(e)))
}

/// [`parts_of`] in a whole world.
pub(crate) fn own_parts(world: &World, object: Entity) -> Vec<Entity> {
    let children = |e| world.get::<Children>(e).map(|c| c.to_vec()).unwrap_or_default();
    parts_of(object, children, |e| world.get::<LevelObject>(e).is_some())
}

/// What carries what: objects attached to one another, directly or in a row, and
/// what's attached to the player's view, which the player carries. They don't bump
/// into each other: a sword doesn't push the hand that holds it. Physics asks it as
/// its collision hooks.
#[derive(SystemParam)]
pub(crate) struct Carriers<'w, 's> {
    attached: Query<'w, 's, (), With<AttachedInPlay>>,
    owners: Query<'w, 's, &'static ColliderOwner>,
    parents: Query<'w, 's, &'static ChildOf>,
    views: Query<'w, 's, (), Or<(With<PlayerCamera>, With<PlayerViewArm>)>>,
    players: Query<'w, 's, Entity, With<PlayerController>>,
}

impl Carriers<'_, '_> {
    /// What carries the object `collider` is of in the end; that object itself if
    /// it isn't attached.
    fn carrier(&self, collider: Entity) -> Entity {
        let top = self.parents.root_ancestor(self.owners.get(collider).map_or(collider, |owner| owner.0));
        if self.views.contains(top) { self.players.iter().next().unwrap_or(top) } else { top }
    }

    /// Whether `collider` is of something that `object`, which isn't attached,
    /// carries (or of it itself).
    pub(crate) fn carries(&self, object: Entity, collider: Entity) -> bool {
        !self.attached.is_empty() && self.carrier(collider) == object
    }

    fn apart(&self, a: Entity, b: Entity) -> bool {
        self.attached.is_empty() || self.carrier(a) != self.carrier(b)
    }
}

impl CollisionHooks for Carriers<'_, '_> {
    fn filter_pairs(&self, a: Entity, b: Entity, _commands: &mut Commands) -> bool {
        self.apart(a, b)
    }

    /// Also those that touched already as one was attached to the other.
    fn modify_contacts(&self, contacts: &mut ContactPair, _commands: &mut Commands) -> bool {
        self.apart(contacts.collider1, contacts.collider2)
    }
}

/// Moves colliders with their meshes and drops those whose mesh is gone.
fn follow_sources(
    mut commands: Commands,
    mut colliders: Query<(Entity, &WorldCollider, &mut Transform, Option<(&mut Collider, &mut ScaleInShape)>)>,
    sources: Query<Ref<GlobalTransform>, With<Mesh3d>>,
    mut moved: ResMut<MovedColliders>,
) {
    for (entity, collider, mut transform, in_shape) in &mut colliders {
        match sources.get(collider.source) {
            Ok(global) if global.is_changed() => {
                let mut now = global.compute_transform();
                if let Some((mut shape, mut in_it)) = in_shape {
                    let new = std::mem::replace(&mut now.scale, Vec3::ONE);
                    // (Flattened to nothing, it has no hull: it stays as it was.)
                    if let Some(hull) = (new != in_it.scale).then(|| scaled_hull(&shape, in_it.collision, new / in_it.scale)).flatten() {
                        (*shape, in_it.scale) = (hull, new);
                        moved.0.insert(entity);
                    }
                }
                if transform.set_if_neq(now) {
                    moved.0.insert(entity);
                }
            }
            Ok(_) => {}
            Err(_) => commands.entity(entity).despawn(),
        }
    }
}

/// A hull again, its points this much further apart.
fn scaled_hull(hull: &Collider, collision: ModelCollision, by: Vec3) -> Option<Collider> {
    let points = hull.shape().as_convex_polyhedron()?.points().iter().map(|point| Vec3::from(*point) * by);
    hull_of(points.collect(), collision).filter(|hull| hull.mass(1.0) > 0.0)
}

/// Starts simulating props once their meshes are loaded.
#[allow(clippy::type_complexity)]
fn build_props(
    mut commands: Commands,
    ready: Res<CollisionReady>,
    meshes: Res<Assets<Mesh>>,
    new: Query<
        (Entity, &PhysicsProp, &LevelObject, &Transform, &GlobalTransform, Option<&EarlyPushes>, Option<&NewBody>, Has<ObjectHeld>),
        (Without<PropState>, Without<ChildOf>),
    >,
    parts: Query<(&Mesh3d, &GlobalTransform, Has<ColliderBuilt>)>,
    (children, objects): (Query<&Children>, Query<(), With<LevelObject>>),
    colliders: Query<(Entity, &WorldCollider)>,
    files: Option<Res<ModelImports>>,
) {
    // Nothing may fall before there is something to land on.
    if !ready.loaded {
        return;
    }
    for (source, prop, object, start, global, early, again, held) in &new {
        // The body has no scale; it's applied to the collider's points.
        let (scale, rotation, translation) = global.to_scale_rotation_translation();
        let body = Transform::from_translation(translation).with_rotation(rotation);
        let to_body = body.compute_matrix().inverse();

        // Not what's attached to it: that's no part of its shape.
        let own = parts_of(source, |e| children.get(e).map(|c| c.to_vec()).unwrap_or_default(), |e| objects.contains(e));
        let parts: Vec<_> = own.iter().filter_map(|e| parts.get(*e).ok()).collect();
        // Still loading: try again next frame.
        if parts.is_empty() || parts.iter().any(|(mesh, ..)| meshes.get(&mesh.0).is_none()) {
            continue;
        }

        // Round shapes exactly (a many-sided hull wobbles and falls over);
        // the convex hull of each mesh, or its box, for everything else.
        let same = |a: f32, b: f32| (a - b).abs() < 1e-3;
        let (round, uniform) = (same(scale.x, scale.z), same(scale.x, scale.y));
        let exact = match object.0 {
            ObjectKind::Primitive { ref shape, .. } => match *shape {
                Shape::Sphere { radius } if round && uniform => {
                    Some(Collider::sphere(radius * scale.x.abs()))
                }
                Shape::Capsule { radius, length } if round && uniform => {
                    Some(Collider::capsule(radius * scale.x.abs(), length * scale.y.abs()))
                }
                Shape::Cylinder { radius, height } if round => {
                    Some(Collider::cylinder(radius * scale.x.abs(), height * scale.y.abs()))
                }
                _ => None,
            },
            _ => None,
        };
        let collision = collision_of(object, files.as_deref());
        let collider = exact.or_else(|| {
            let hulls: Vec<_> = parts
                .iter()
                .filter_map(|(mesh, part, _)| {
                    let to_body = to_body * part.compute_matrix();
                    let points = hull_points(meshes.get(&mesh.0)?, collision)?;
                    hull_of(points.into_iter().map(|p| to_body.transform_point3(p)).collect(), collision)
                })
                .map(|hull| (Position::default(), Rotation::default(), hull))
                .collect();
            (!hulls.is_empty()).then(|| Collider::compound(hulls))
        });
        let volume = collider.as_ref().map_or(0.0, |c| c.mass(1.0));
        let Some(collider) = collider.filter(|_| volume > 0.0) else {
            warn!("No physics for {source}: its meshes have no volume, so it stays fixed");
            commands.entity(source).insert(PropState::Solid).remove::<(EarlyPushes, NewBody)>();
            continue;
        };
        // Turned on while playing: its body is instead of what it was solid by.
        if parts.iter().any(|(.., solid)| *solid) {
            for (collider, _) in colliders.iter().filter(|(_, collider)| own.contains(&collider.source)) {
                commands.entity(collider).despawn();
            }
        }
        let collider_center = collider.center_of_mass();
        // It goes on as the body it had, if this one is for another size.
        let velocity = again.map_or(prop.start_speed.into(), |a| a.velocity);
        let mut spawned = commands.spawn((
            PropBody {
                source,
                start: again.map_or(*start, |a| a.start),
                scale: start.scale,
            },
            ColliderOwner(source),
            if held { RigidBody::Kinematic } else { RigidBody::Dynamic },
            collider,
            ColliderDensity(prop.mass.max(0.01) / volume),
            ExternalImpulse::default().with_persistence(false),
            TransformInterpolation,
            // Its hits are heard ([`hear_contacts`]).
            CollisionEventsEnabled,
            VelocityBeforeStep::default(),
            body,
            (
                GravityScale(prop.gravity),
                // The floor has ordinary values; the object's own should count most.
                Friction::new(prop.friction.max(0.0)).with_combine_rule(CoefficientCombine::GeometricMean),
                Restitution::new(prop.bounciness.clamp(0.0, 1.0)).with_combine_rule(CoefficientCombine::Max),
                LinearDamping(prop.drag.max(0.0)),
                AngularDamping(prop.spin_drag.max(0.0)),
                LinearVelocity(velocity),
                AngularVelocity(again.map_or(Vec3::ZERO, |a| a.spin)),
                prop.locked_axes(),
            ),
        ));
        // Given a push before it started, something moved it already.
        if again.map_or(prop.waits, |a| a.waits) && early.is_none() {
            // Weightless, until something moves it.
            let waiting = Waiting { gravity: prop.gravity, start_speed: prop.start_speed.into() };
            spawned.insert((waiting, GravityScale(0.0), LinearVelocity::ZERO));
        }
        if prop.precise {
            spawned.insert(SweptCcd::default());
        }
        if !prop.hit_sound.is_empty() {
            spawned.insert(HitSound { sound: prop.hit_sound.clone(), wait: 0.0 });
        }
        if let Some(early) = early {
            // Given before it started: its speed from now, then the pushes.
            let mut speed = early.velocity.unwrap_or(velocity) + early.speed_change;
            for (axis, locked) in prop.lock_move.iter().enumerate() {
                if *locked {
                    speed[axis] = 0.0;
                }
            }
            let center = body.transform_point(collider_center);
            let mut impulse = ExternalImpulse::default().with_persistence(false);
            for (push, at) in &early.impulses {
                impulse.apply_impulse_at_point(*push, at.unwrap_or(center), center);
            }
            spawned.insert((LinearVelocity(speed), impulse));
        }
        let body = spawned.id();
        commands.entity(source).insert(PropState::Simulated(body)).remove::<(EarlyPushes, NewBody)>();
    }
}

/// Copies the simulated movement to the visible objects.
pub(crate) fn move_props(
    mut commands: Commands,
    bodies: Query<(Entity, &PropBody, &Transform)>,
    mut sources: Query<&mut Transform, Without<PropBody>>,
) {
    for (entity, prop, body) in &bodies {
        let Ok(mut source) = sources.get_mut(prop.source) else {
            commands.entity(entity).despawn();
            continue;
        };
        let moved = body.with_scale(source.scale);
        source.set_if_neq(moved);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        level::{spawn_object, LevelObjectData},
        testing::{floor, run, solid, stop, test_app},
    };

    fn ball(x: f32, y: f32, prop: PhysicsProp) -> LevelObjectData {
        let mut ball = solid(Shape::Sphere { radius: 0.25 }, Transform::from_xyz(x, y, 0.0));
        ball.physics = Some(prop);
        ball
    }

    fn place(app: &App, id: Entity) -> Vec3 {
        app.world().get::<Transform>(id).unwrap().translation
    }

    #[test]
    fn settings_of_physics_objects() {
        let mut app = test_app(60.0);
        spawn_object(app.world_mut(), &floor());
        let mut add = |x: f32, y: f32, prop| spawn_object(app.world_mut(), &ball(x, y, prop));
        let normal = add(0.0, 2.0, default());
        let floats = add(2.0, 2.0, PhysicsProp { gravity: 0.0, ..default() });
        let bounces = add(4.0, 2.0, PhysicsProp { bounciness: 0.9, ..default() });
        let held = add(6.0, 2.0, PhysicsProp { lock_move: [false, true, false], ..default() });
        let thrown = add(8.0, 2.0, PhysicsProp { start_speed: [0.0, 0.0, 3.0], gravity: 0.0, ..default() });
        let waits = add(10.0, 2.0, PhysicsProp { waits: true, ..default() });
        let hit = add(12.0, 2.0, PhysicsProp { waits: true, ..default() });
        add(12.0, 5.0, PhysicsProp { gravity: 1.0, ..default() });

        let mut highest: f32 = 0.0;
        for frame in 0..180 {
            app.update();
            if frame > 50 {
                highest = highest.max(place(&app, bounces).y);
            }
        }
        assert!((place(&app, normal).y - 0.25).abs() < 0.05);
        assert!((place(&app, floats).y - 2.0).abs() < 0.01);
        assert!(highest > 1.2, "{highest}");
        assert!((place(&app, held).y - 2.0).abs() < 0.01);
        assert!(place(&app, thrown).z > 4.0);
        assert!((place(&app, waits).y - 2.0).abs() < 0.01, "nothing touched it");
        assert!(place(&app, hit).y < 1.0, "something fell on it");

        // Stop puts everything back.
        stop(&mut app);
        assert_eq!(place(&app, normal), Vec3::new(0.0, 2.0, 0.0));
    }

    #[test]
    fn falls_through_what_is_not_solid() {
        let mut app = test_app(60.0);
        spawn_object(app.world_mut(), &floor());
        let shelf = |x: f32| solid(Shape::Cuboid { size: [1.0, 0.1, 1.0] }, Transform::from_xyz(x, 1.0, 0.0));
        spawn_object(app.world_mut(), &shelf(0.0));
        spawn_object(app.world_mut(), &LevelObjectData { no_collision: true, ..shelf(3.0) });
        let [on, through] = [0.0, 3.0].map(|x| spawn_object(app.world_mut(), &ball(x, 2.0, default())));
        run(&mut app, 2.0);
        assert!(place(&app, on).y > 1.2);
        assert!(place(&app, through).y < 0.3);
    }

    /// A static floor showing its lightmap (lit per pixel, a copy of its mesh in
    /// its place) is solid as play starts, and tools find its triangles.
    #[test]
    fn a_floor_showing_its_lightmap_is_solid() {
        use crate::{
            lightmap::{BakeLightmapsRequest, LightmapPlugin},
            render::{
                lighting::{ActiveLightingMethod, LightingMethod},
                light_groups::OnLightmap,
                LightMobility, NosPointLight,
            },
        };
        let mut app = crate::testing::test_app_with(60.0, LightmapPlugin);
        app.insert_resource(ActiveLightingMethod(LightingMethod::PerPixel));
        stop(&mut app); // baked while editing, as Build > Bake Lighting is
        let floor = solid(Shape::Cuboid { size: [6.0, 0.2, 6.0] }, Transform::from_xyz(0.0, -0.1, 0.0)).with_static();
        spawn_object(app.world_mut(), &floor);
        app.world_mut().spawn((NosPointLight { mode: LightMobility::Baked, ..default() }, Transform::from_xyz(1.0, 2.0, 1.0)));
        let ball = spawn_object(app.world_mut(), &ball(0.0, 2.0, default()));
        run(&mut app, 0.1);
        app.world_mut().send_event(BakeLightmapsRequest);
        let started = std::time::Instant::now();
        let shown = loop {
            app.update();
            let mut shown = app.world_mut().query_filtered::<Entity, With<OnLightmap>>();
            if let Some(shown) = shown.iter(app.world()).next() {
                break shown;
            }
            assert!(started.elapsed() < std::time::Duration::from_secs(60), "its lightmap was never shown");
            std::thread::sleep(std::time::Duration::from_millis(1));
        };
        let mesh = app.world().get::<Mesh3d>(shown).unwrap().0.clone();
        // Play: its collision is made from that mesh, and the ball lands on it.
        app.world_mut().resource_mut::<NextState<EngineMode>>().set(EngineMode::Playing);
        run(&mut app, 2.0);
        let mut colliders = app.world_mut().query::<&WorldCollider>();
        assert!(colliders.iter(app.world()).any(|collider| collider.source == shown));
        assert!(app.world().get::<Mesh3d>(shown).unwrap().0 == mesh, "still showing its lightmap");
        assert!((place(&app, ball).y - 0.25).abs() < 0.05, "{}", place(&app, ball));
        // Tools find the triangles of the mesh it shows.
        let at = *app.world().get::<GlobalTransform>(shown).unwrap();
        let mut found = Vec::new();
        triangles_near(app.world().resource::<Assets<Mesh>>().get(&mesh).unwrap(), &at, (Vec3::ZERO, Vec3::splat(0.5)), &mut found);
        assert!(!found.is_empty());
    }

    /// The faces of a hull look straight out of it however unevenly it's scaled.
    #[test]
    fn an_unevenly_scaled_hull_has_the_right_faces() {
        let (hull, cuboid) = (ModelCollision::Hull, ModelCollision::Box);
        for (collision, scale) in [(hull, Vec3::new(4.0, 1.0, 1.0)), (hull, Vec3::new(-4.0, 1.0, 0.5)), (cuboid, Vec3::new(-4.0, 1.0, 0.5))] {
            let mut app = test_app(60.0);
            let mesh = Mesh::from(Cone { radius: 1.0, height: 2.0 });
            let mesh = app.world_mut().resource_mut::<Assets<Mesh>>().add(mesh);
            let files = app.world_mut().get_resource_or_init::<ModelImports>().clone();
            files.remember(&"cone.glb".into(), &crate::import::ModelImport { collision, ..default() });
            let kind = ObjectKind::Model { path: "cone.glb".into(), animated: false, autoplay: None };
            let cone = spawn_object(app.world_mut(), &LevelObjectData::new("Cone", Transform::from_xyz(3.0, 1.0, 0.0).with_scale(scale), kind));
            app.world_mut().entity_mut(cone).with_child((Mesh3d(mesh), Transform::default()));
            run(&mut app, 0.1);
            // Scaled again after it's there.
            let wider = Transform::from_xyz(3.0, 1.0, 0.0).with_scale(scale * Vec3::new(-1.0, 1.0, 2.0));
            *app.world_mut().get_mut::<Transform>(cone).unwrap() = wider;
            run(&mut app, 0.1);
            let world = app.world_mut();
            let shape = world.query_filtered::<&Collider, With<WorldCollider>>().iter(world).find_map(|c| c.shape_scaled().as_convex_polyhedron().cloned());
            let shape = shape.expect("a hull");
            let points = shape.points();
            let widest = points.iter().map(|p| p.x.abs()).fold(0.0, f32::max);
            let deepest = points.iter().map(|p| p.z.abs()).fold(0.0, f32::max);
            assert!((widest - 4.0).abs() < 0.1 && (deepest - 2.0 * scale.z).abs() < 0.1, "{widest} {deepest}");
            for face in shape.faces() {
                let on_it = shape.vertices_adj_to_face()[face.first_vertex_or_edge as usize];
                let height = points[on_it as usize].coords.dot(&face.normal);
                assert!(points.iter().all(|p| p.coords.dot(&face.normal) < height + 1e-3), "{collision:?} {scale}: {:?}", face.normal);
            }
        }
    }

    /// A model of an open tray 1 m high and 2 m wide, its inside 1 m wide, whose file is
    /// solid as `collision`, with its one part.
    fn tray(app: &mut App, x: f32, collision: ModelCollision, look: impl FnOnce(&mut LevelObjectData)) -> Entity {
        let wall = |x: f32| Mesh::from(Cuboid::new(0.5, 1.0, 2.0)).translated_by(Vec3::new(x, 0.5, 0.0));
        let mut mesh = wall(-0.75);
        mesh.merge(&wall(0.75)).unwrap();
        let mesh = app.world_mut().resource_mut::<Assets<Mesh>>().add(mesh);
        let path = format!("{collision:?}.glb");
        let files = app.world_mut().get_resource_or_init::<ModelImports>().clone();
        files.remember(&path.clone().into(), &crate::import::ModelImport { collision, ..default() });
        let mut data = LevelObjectData::new("Tray", Transform::from_xyz(x, 0.0, 0.0), ObjectKind::Model { path, animated: false, autoplay: None });
        look(&mut data);
        let tray = spawn_object(app.world_mut(), &data);
        app.world_mut().entity_mut(tray).with_child((Mesh3d(mesh), Transform::default()));
        tray
    }

    /// A model is solid as its file's import settings say, unless the object isn't at all;
    /// and what a tool asks of the level agrees with play.
    #[test]
    fn a_model_is_solid_as_its_file_says() {
        let mut app = test_app(60.0);
        spawn_object(app.world_mut(), &floor());
        let player = LevelObjectData::new("Player", Transform::from_xyz(0.0, 0.0, 10.0), ObjectKind::Player);
        spawn_object(app.world_mut(), &player);
        let kinds = [ModelCollision::Triangles, ModelCollision::Hull, ModelCollision::Box, ModelCollision::None];
        for (i, collision) in kinds.into_iter().enumerate() {
            tray(&mut app, i as f32 * 4.0, collision, |_| {});
        }
        tray(&mut app, 16.0, ModelCollision::Box, |object| object.no_collision = true);
        app.update();
        let world = app.world_mut();
        let player = world.query_filtered::<Entity, With<Character>>().single(world).unwrap();
        let mut floors = |x: f32| {
            let down = Ray3d::new(Vec3::new(x, 5.0, 0.0), Dir3::NEG_Y);
            crate::character::place_to_stand(world, player, down).map(|place| (place.y * 10.0).round() / 10.0)
        };
        assert_eq!([0.0, 4.0, 8.0, 12.0, 16.0].map(&mut floors), [0.0, 1.0, 1.0, 0.0, 0.0].map(Ok), "inside");
        assert_eq!([0.75, 4.75, 8.75, 12.75, 16.75].map(&mut floors), [1.0, 1.0, 1.0, 0.0, 0.0].map(Ok), "on its side");

        let inside = [0.0, 4.0, 8.0, 12.0, 16.0].map(|x| spawn_object(app.world_mut(), &ball(x, 2.0, default())));
        let side = [0.75, 12.75].map(|x| spawn_object(app.world_mut(), &ball(x, 2.0, default())));
        run(&mut app, 1.5);
        let high = |balls: &[Entity]| balls.iter().map(|ball| place(&app, *ball).y > 1.0).collect::<Vec<_>>();
        assert_eq!(high(&inside), [false, true, true, false, false]);
        assert_eq!(high(&side), [true, false]);
    }

    /// What physics moves has no dents, whatever its file says: hulls, or boxes.
    #[test]
    fn a_model_physics_moves_has_hulls_or_boxes() {
        let mut app = test_app(60.0);
        spawn_object(app.world_mut(), &floor());
        let kinds = [ModelCollision::Triangles, ModelCollision::Hull, ModelCollision::Box, ModelCollision::None];
        let trays = [0.0, 4.0, 8.0, 12.0].map(|x| tray(&mut app, x, kinds[(x / 4.0) as usize], |object| object.physics = Some(default())));
        run(&mut app, 0.5);
        for (tray, kind) in trays.into_iter().zip(kinds) {
            let Some(PropState::Simulated(body)) = app.world().get(tray) else { panic!("{kind:?} isn't simulated") };
            let shape = app.world().get::<Collider>(*body).unwrap();
            assert!((shape.mass(1.0) - 4.0).abs() < 0.05, "{kind:?}: filled, 2 x 1 x 2 m: {}", shape.mass(1.0));
            assert!(place(&app, tray).y.abs() < 0.05, "{kind:?}: on the floor");
        }
    }

    /// Not a floor's: a box around it, or else what's drawn, and never a panic.
    #[test]
    fn shapes_of_flat_and_broken_meshes() {
        let floor = Mesh::from(Plane3d::default().mesh().size(4.0, 4.0));
        let shape = |collision| hull_shape(&floor, collision, Vec3::ONE);
        assert!([ModelCollision::Triangles, ModelCollision::Hull].map(shape).iter().all(Option::is_none), "as it's drawn");
        let hit = shape(ModelCollision::Box).expect("a box").cast_ray(Vec3::ZERO, Quat::IDENTITY, Vec3::Y, Vec3::NEG_Y, 5.0, true);
        assert!(hit.is_some_and(|(far, _)| (far - 1.0).abs() < 0.01), "{hit:?}");
        let mirrored = hull_shape(&floor, ModelCollision::Box, Vec3::new(-2.0, 3.0, 1.0)).expect("mirrored").mass(1.0);
        assert!((mirrored - 8.0 * 4.0 * THINNEST_BOX * 3.0).abs() < 1e-3, "its sides look out: {mirrored}");
        let broken = Mesh::from(Cuboid::default()).with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, vec![[f32::NAN; 3]; 24]);
        assert!(hull_points(&broken, ModelCollision::Box).is_none());
        assert!(hull_points(&broken, ModelCollision::Hull).and_then(|points| hull_of(points, ModelCollision::Hull)).is_none());
    }

    #[test]
    fn hits_are_heard_once() {
        let mut app = test_app(60.0);
        spawn_object(app.world_mut(), &floor());
        let sound = PhysicsProp { hit_sound: "tone.wav".into(), ..default() };
        spawn_object(app.world_mut(), &ball(0.0, 2.0, sound));
        let mut hits = 0;
        for _ in 0..120 {
            app.update();
            let mut bodies = app.world_mut().query::<&HitSound>();
            hits += bodies.iter(app.world()).filter(|h| h.wait == 0.15).count();
        }
        assert_eq!(hits, 1);
    }

    /// Frames a hit sound played in, over `seconds`.
    fn sounds_in(app: &mut App, seconds: f32) -> usize {
        let mut sounds = 0;
        for _ in 0..(seconds * 60.0) as u32 {
            app.update();
            let mut bodies = app.world_mut().query::<&HitSound>();
            sounds += bodies.iter(app.world()).filter(|h| h.wait == 0.15).count();
        }
        sounds
    }

    #[test]
    fn only_real_hits_are_heard() {
        let mut app = test_app(60.0);
        spawn_object(app.world_mut(), &floor());
        let sound = sound_prop();
        let [set, kicked] = [0.0, 3.0].map(|x| spawn_object(app.world_mut(), &ball(x, 2.0, sound.clone())));
        assert_eq!(sounds_in(&mut app, 0.5), 0);

        // Its speed set, or a sudden push, by game code: nothing hit.
        let body = |app: &App, e| match app.world().get::<PropState>(e) {
            Some(PropState::Simulated(body)) => *body,
            _ => panic!("{e} has no body"),
        };
        let set_body = body(&app, set);
        app.world_mut().get_mut::<LinearVelocity>(set_body).unwrap().0 = Vec3::new(0.0, 0.0, 6.0);
        let kicked_body = body(&app, kicked);
        app.world_mut().get_mut::<ExternalImpulse>(kicked_body).unwrap().apply_impulse(Vec3::new(0.0, 0.0, -180.0));
        // One spawned and thrown the same frame, before its body is made.
        let thrown = spawn_object(app.world_mut(), &ball(6.0, 2.0, sound));
        let early = EarlyPushes { velocity: Some(Vec3::new(0.0, 0.0, 6.0)), ..default() };
        app.world_mut().entity_mut(thrown).insert(early);
        assert_eq!(sounds_in(&mut app, 1.0), 0);
        assert!(place(&app, thrown).z > 3.0 && place(&app, kicked).z < -3.0, "they moved");

        // A real hit is: one weightless ball thrown at another.
        let target = spawn_object(app.world_mut(), &ball(10.0, 2.0, sound_prop()));
        let mut thrower = ball(12.0, 2.0, sound_prop());
        thrower.physics.as_mut().unwrap().start_speed = [-4.0, 0.0, 0.0];
        spawn_object(app.world_mut(), &thrower);
        assert_eq!(sounds_in(&mut app, 1.0), 2, "both hear it");
        assert!(place(&app, target).x < 10.0, "pushed");
    }

    fn sound_prop() -> PhysicsProp {
        PhysicsProp { hit_sound: "tone.wav".into(), gravity: 0.0, ..default() }
    }

    #[test]
    fn old_levels_only_have_a_mass() {
        let prop: PhysicsProp = ron::from_str("(mass: 12.0)").unwrap();
        assert_eq!(prop, PhysicsProp { mass: 12.0, ..default() });
    }
}
