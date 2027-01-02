//! Pawns and characters: the things a player or an AI controls.
//!
//! * [`Pawn`]: holds *what its controller wants* (walk there, look there, jump).
//!   Game code fills it: the player's class from its input actions and a
//!   monster's `on_tick` with `ctx.motion().add_input` and
//!   `ctx.movement().jump()`, or a move from `ctx.nav().move_to`
//!   ([`crate::nav`]); game code turns the player's look with
//!   `ctx.motion().add_yaw_input` / `add_pitch_input`.
//! * [`Character`]: a pawn that walks. A kinematic capsule moved with shape
//!   casts against the level's colliders (see [`crate::physics`]): slides along
//!   walls, walks slopes, climbs steps, falls, jumps and pushes props.

use std::cell::RefCell;

use avian3d::prelude::{
    Collider, CollisionLayers, ComputedCenterOfMass, ComputedMass, ExternalImpulse, LayerMask, LinearVelocity, RigidBody,
    ShapeCastConfig, SpatialQuery, SpatialQueryFilter,
};
use bevy::prelude::*;

mod place;

pub use place::{place_to_stand, NoPlace};

use crate::{
    actor::{PlaySet, StopSet},
    collision::ResolvedCollision,
    physics::{Carriers, CharacterHitsFromPhysics, ColliderOwner, CollisionReady, PropBody, SolidHit},
    teleport::ObjectHeld,
    world_rules::{WorldRules, STANDARD_GRAVITY},
    EngineMode,
};

pub struct CharacterPlugin;

impl Plugin for CharacterPlugin {
    fn build(&self, app: &mut App) {
        app.register_type::<Character>()
            .add_systems(OnExit(EngineMode::Playing), end_motion.in_set(StopSet::Cleanup))
            .add_systems(
                Update,
                (begin_motion, move_characters, use_up_input, move_bodies)
                    .chain()
                    .in_set(PlaySet::Movement),
            );
    }
}

/// Something that can be controlled, by the player or by code.
#[derive(Component, Clone, Debug, Default)]
pub struct Pawn {
    /// Where to walk this frame, in world space; length 0 to 1 is part of full
    /// speed. What the controller and `ctx.motion().add_input` added up; used up
    /// by the movement each frame (Unreal: the pending movement input vector).
    pub movement: Vec3,
    /// Set to jump (`ctx.movement().jump()`); cleared by the next movement,
    /// whether it could jump or not (Unreal: `bPressedJump`).
    pub jump: bool,
    /// Where it looks, in radians. Yaw 0 is -Z.
    pub yaw: f32,
    pub pitch: f32,
}

/// A [`Pawn`] that walks on the level. Sizes are in metres.
#[derive(Component, Clone, Debug, Reflect)]
#[require(Pawn)]
pub struct Character {
    /// Full speed, metres per second; running is a game setting it higher
    /// (`ctx.movement().set_max_walk_speed`).
    pub walk_speed: f32,
    /// Turn to face the way it walks; otherwise it faces [`Pawn::yaw`], the way
    /// its controller looks. Unreal: `bOrientRotationToMovement`, and
    /// `bUseControllerRotationYaw` when off.
    pub face_movement: bool,
    pub turn_speed: f32,
    pub radius: f32,
    pub height: f32,
    pub eye_height: f32,
    /// Tallest ledge walked up without jumping.
    pub step_height: f32,
    pub max_slope_degrees: f32,
    /// How high it jumps, in metres, in Earth's gravity: higher where the
    /// level's is weaker.
    pub jump_height: f32,
    /// How much harder than other things it falls: the level's gravity
    /// (Level Settings > World) times this. Unreal:
    /// `UCharacterMovementComponent::GravityScale`.
    pub gravity_scale: f32,
    /// How hard it pushes physics props, in newtons.
    pub push_force: f32,
    /// Loudness of its footsteps; what they sound like depends on the floor.
    pub step_volume: f32,
}

impl Default for Character {
    fn default() -> Self {
        Self {
            walk_speed: 4.0,
            face_movement: true,
            turn_speed: 12.0,
            radius: 0.4,
            height: 1.8,
            eye_height: 1.6,
            step_height: 0.35,
            max_slope_degrees: 46.0,
            jump_height: 1.2,
            // 20 m/s² on Earth, stronger than real: floaty jumps feel bad.
            gravity_scale: 20.0 / -STANDARD_GRAVITY,
            push_force: 600.0,
            step_volume: 1.0,
        }
    }
}

impl Character {
    /// Collision shape. Thinner by [`SKIN`], so the visible body touches
    /// surfaces exactly.
    fn capsule(&self) -> Collider {
        Collider::capsule(self.capsule_radius(), (self.height - 2.0 * self.radius).max(0.01))
    }

    fn capsule_radius(&self) -> f32 {
        self.radius - SKIN
    }

    /// Metres per footstep: longer when faster.
    pub(crate) fn step_length(&self, speed: f32) -> f32 {
        0.8 + speed * 0.16
    }

    /// Middle of the capsule, from the feet.
    fn center(&self) -> Vec3 {
        Vec3::Y * self.height * 0.5
    }
}

/// Per-play state of a character.
#[derive(Component, Clone, Debug)]
pub struct CharacterMotion {
    pub start: Transform,
    pub velocity: Vec3,
    /// How fast and which way it went in its last movement, m/s: as far as it got
    /// (along a wall it walks into, nothing into it), as Unreal's walking sets
    /// `Velocity` from where it ended up. What `movement.velocity` gives.
    pub moved: Vec3,
    pub grounded: bool,
    /// What it stood on at the end of its last movement: none in the air.
    pub(crate) floor: Option<Floor>,
    /// False until the starting spot was checked for overlaps.
    placed: bool,
    /// The capsule other things collide with.
    pub(crate) body: Entity,
    /// The colliders its movement ran into lately, with when (`Time`'s
    /// seconds): a hit is told once, not every frame it walks into a wall.
    touching: Vec<(Entity, f32)>,
}

impl CharacterMotion {
    /// It was put somewhere by something else than its own movement
    /// ([`crate::teleport`]): it goes on from there, lifted out of what it was
    /// put into.
    pub(crate) fn was_put(&mut self, keep_velocity: bool) {
        if !keep_velocity {
            self.velocity = Vec3::ZERO;
            self.moved = Vec3::ZERO;
        }
        (self.grounded, self.placed) = (false, false);
        self.floor = None;
        self.touching.clear();
    }
}

/// The floor a character stands on, as its movement found it: the collider, where the
/// capsule touches it and the way it faces there. Unreal: `FFindFloorResult`'s
/// `HitResult`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Floor {
    pub(crate) collider: Entity,
    pub(crate) point: Vec3,
    pub(crate) normal: Vec3,
}

impl Floor {
    fn of(hit: &Hit) -> Self {
        Self { collider: hit.entity, point: hit.point, normal: hit.normal }
    }
}

/// What physics props bump into: a capsule that follows the character. Separate
/// from it, like the level's colliders.
#[derive(Component)]
struct CharacterBody {
    character: Entity,
}

fn begin_motion(
    mut commands: Commands,
    mut characters: Query<(Entity, &Transform, &Character, &mut Pawn), Without<CharacterMotion>>,
) {
    for (entity, transform, p, mut pawn) in &mut characters {
        // Look the way the object faces in the level.
        pawn.yaw = transform.rotation.to_euler(EulerRot::YXZ).0;
        pawn.pitch = 0.0;
        let body = commands
            .spawn((
                CharacterBody { character: entity },
                ColliderOwner(entity),
                RigidBody::Kinematic,
                p.capsule(),
                Transform::from_translation(transform.translation + p.center()),
            ))
            .id();
        commands.entity(entity).insert(CharacterMotion {
            start: *transform,
            velocity: Vec3::ZERO,
            moved: Vec3::ZERO,
            grounded: false,
            floor: None,
            placed: false,
            body,
            touching: Vec::new(),
        });
    }
}

fn end_motion(
    mut commands: Commands,
    mut characters: Query<(Entity, &mut Transform, &CharacterMotion)>,
    bodies: Query<Entity, With<CharacterBody>>,
) {
    for body in &bodies {
        commands.entity(body).despawn();
    }
    for (entity, mut transform, motion) in &mut characters {
        *transform = motion.start;
        commands.entity(entity).remove::<CharacterMotion>();
    }
}

/// Moves the capsule props collide with to where the player is now.
fn move_bodies(
    mut commands: Commands,
    mut bodies: Query<(Entity, &CharacterBody, &mut Transform)>,
    characters: Query<(&Transform, &Character), Without<CharacterBody>>,
) {
    for (entity, body, mut transform) in &mut bodies {
        match characters.get(body.character) {
            Ok((transform_of, p)) => transform.translation = transform_of.translation + p.center(),
            Err(_) => commands.entity(entity).despawn(),
        }
    }
}

type PropQuery<'w, 's> = Query<
    'w,
    's,
    (
        &'static Transform,
        &'static LinearVelocity,
        &'static ComputedMass,
        &'static ComputedCenterOfMass,
        &'static mut ExternalImpulse,
    ),
    (With<PropBody>, Without<Character>),
>;

/// Pushes the props the player walked into, up to the player's speed.
fn push_props(props: &mut PropQuery, touched: &[Hit], velocity: Vec3, force: f32, dt: f32) {
    let mut done = Vec::new();
    for hit in touched {
        let Ok((transform, prop_velocity, mass, center, mut impulse)) = props.get_mut(hit.entity)
        else {
            continue;
        };
        // Not what the player stands on; and each prop once.
        if hit.normal.y > 0.7 || done.contains(&hit.entity) {
            continue;
        }
        done.push(hit.entity);
        let into = -Vec3::new(hit.normal.x, 0.0, hit.normal.z).normalize_or_zero();
        // Several frames can pass before physics uses the impulse.
        let pending = impulse.impulse().dot(into);
        let missing = (velocity.dot(into) - prop_velocity.dot(into)) * mass.value() - pending;
        let push = missing.min(force * dt);
        if push > 0.0 {
            // Level with the centre, so tall things slide rather than topple.
            let center_of_mass = transform.transform_point(center.0);
            let point = hit.point.with_y(center_of_mass.y);
            impulse.apply_impulse_at_point(into * push, point, center_of_mass);
        }
    }
}

/// How long, in seconds, something the character's movement ran into counts as
/// still touched: running into it again within that is the same hit.
const TOUCH_MEMORY: f32 = 0.2;

/// Tells what the character's movement ran into this frame ([`SolidHit`]), if
/// it wasn't touching it a moment before: once as it walks into a wall, lands
/// on a floor or bumps a crate, not every frame it keeps pushing. What physics
/// just told hitting it (`from_physics`, a thing thrown at it) counts as touched.
fn tell_hits(
    motion: &mut CharacterMotion,
    touched: Vec<Hit>,
    from_physics: &[(Entity, Entity)],
    now: f32,
    hits: &mut EventWriter<SolidHit>,
) {
    motion.touching.retain(|(_, when)| now - when < TOUCH_MEMORY);
    for &(_, other) in from_physics.iter().filter(|(body, _)| *body == motion.body) {
        match motion.touching.iter_mut().find(|(e, _)| *e == other) {
            Some(touching) => touching.1 = now,
            None => motion.touching.push((other, now)),
        }
    }
    for hit in touched {
        if let Some(touching) = motion.touching.iter_mut().find(|(e, _)| *e == hit.entity) {
            touching.1 = now;
            continue;
        }
        motion.touching.push((hit.entity, now));
        hits.write(SolidHit { first: motion.body, second: hit.entity, point: hit.point, normal: hit.normal, impulse: 0.0 });
    }
}

pub(crate) fn move_characters(
    time: Res<Time>,
    ready: Res<CollisionReady>,
    query: SpatialQuery,
    mut characters: Query<(Entity, &mut Transform, &Character, &mut Pawn, &mut CharacterMotion), Without<ObjectHeld>>,
    carriers: Carriers,
    mut props: PropQuery,
    mut hits: EventWriter<SolidHit>,
    mut from_physics: ResMut<CharacterHitsFromPhysics>,
    rules: Option<Res<WorldRules>>,
    (filters, layers): (Query<&ResolvedCollision>, Query<&CollisionLayers>),
) {
    let from_physics = std::mem::take(&mut from_physics.0);
    let gravity = rules.as_ref().map_or(STANDARD_GRAVITY, |r| r.gravity());
    if !ready.is_ready() {
        return;
    }
    // At low frame rates, move in several small steps instead of a huge one.
    let frame = time.delta_secs();
    let steps = (frame / MAX_STEP).ceil().max(1.0);
    let dt = frame / steps;
    for (me, mut transform, p, mut pawn, mut motion) in &mut characters {
        let speed = p.walk_speed;
        let wish = pawn.movement.with_y(0.0).clamp_length_max(1.0);
        motion.velocity.x = wish.x * speed;
        motion.velocity.z = wish.z * speed;
        if std::mem::take(&mut pawn.jump) && motion.grounded {
            motion.velocity.y = (2.0 * p.gravity_scale.max(0.0) * -STANDARD_GRAVITY * p.jump_height).sqrt();
            motion.grounded = false;
        }

        // What it carries isn't in its way, nor what its collision filter and
        // the other's don't both block.
        let mine = filters.get(me).ok().map(|f| (f.layers.filters, f.kind));
        let blocked_by = |collider: Entity| match (mine, layers.get(collider)) {
            (Some((_, kind)), Ok(theirs)) => (theirs.filters & kind) != LayerMask::NONE,
            _ => true,
        };
        let others = |collider: Entity| !carriers.carries(me, collider) && blocked_by(collider);
        let blocks = mine.map_or(LayerMask::ALL, |(blocks, _)| blocks);
        let body = CapsuleMover::new(&query, p, gravity, motion.body, blocks, &others);
        if !motion.placed {
            transform.translation = body.unstick(transform.translation);
            motion.placed = true;
        }
        let walking = Vec3::new(motion.velocity.x, 0.0, motion.velocity.z);
        let mut touched = Vec::new();
        let from = transform.translation;
        for _ in 0..steps as u32 {
            transform.translation = body.step(transform.translation, &mut motion, dt);
            let step_touched = body.touched.take();
            push_props(&mut props, &step_touched, walking, p.push_force, dt);
            touched.extend(step_touched);
        }
        if frame > 0.0 {
            motion.moved = (transform.translation - from) / frame;
        }
        tell_hits(&mut motion, touched, &from_physics, time.elapsed_secs(), &mut hits);

        if !p.face_movement {
            transform.rotation = Quat::from_rotation_y(pawn.yaw);
        } else if wish != Vec3::ZERO {
            let target = Transform::IDENTITY.looking_to(wish, Vec3::Y).rotation;
            let s = (p.turn_speed * frame).min(1.0);
            transform.rotation = transform.rotation.slerp(target, s);
        }
    }
}

/// A frame's movement input is used once, as Unreal's `ConsumeMovementInputVector`.
fn use_up_input(mut pawns: Query<&mut Pawn>) {
    for mut pawn in &mut pawns {
        if pawn.movement != Vec3::ZERO {
            pawn.movement = Vec3::ZERO;
        }
    }
}

/// Gap kept between the collision capsule and the world, so casts never start
/// inside it.
const SKIN: f32 = 0.015;

/// Where a character put at `feet`, partly inside something (usually the floor),
/// stands: the nearest spot above that's `free`, 2 m up at most.
fn lifted(feet: Vec3, free: impl FnMut(&Vec3) -> bool) -> Option<Vec3> {
    (0..=40).map(|i| feet + Vec3::Y * 0.05 * i as f32).find(free)
}

/// Longest time, in seconds, the player moves in one go.
const MAX_STEP: f32 = 0.05;

struct Hit {
    entity: Entity,
    /// How far to move to rest just clear of the surface. Slightly negative
    /// when already too close.
    distance: f32,
    point: Vec3,
    normal: Vec3,
}

/// Collide-and-slide for an upright capsule. Positions are the feet.
struct CapsuleMover<'a, 'w, 's> {
    query: &'a SpatialQuery<'w, 's>,
    shape: Collider,
    center: Vec3,
    step_height: f32,
    gravity: f32,
    min_ground_y: f32,
    filter: SpatialQueryFilter,
    /// Whether a collider can be in its way.
    others: &'a dyn Fn(Entity) -> bool,
    /// What got in the way, for pushing.
    touched: RefCell<Vec<Hit>>,
}

impl<'a, 'w, 's> CapsuleMover<'a, 'w, 's> {
    /// `gravity`: the level's, along the up axis.
    /// `blocks`: the object kinds (layers) it's stopped by.
    fn new(
        query: &'a SpatialQuery<'w, 's>,
        p: &Character,
        gravity: f32,
        own_body: Entity,
        blocks: LayerMask,
        others: &'a dyn Fn(Entity) -> bool,
    ) -> Self {
        Self {
            query,
            shape: p.capsule(),
            center: p.center(),
            filter: SpatialQueryFilter::from_mask(blocks).with_excluded_entities([own_body]),
            others,
            touched: default(),
            step_height: p.step_height,
            gravity: -gravity * p.gravity_scale,
            min_ground_y: p.max_slope_degrees.to_radians().cos(),
        }
    }

    fn cast(&self, feet: Vec3, motion: Vec3) -> Option<Hit> {
        let (dir, length) = Dir3::new_and_length(motion).ok()?;
        let config = ShapeCastConfig {
            max_distance: length + SKIN * 4.0,
            ignore_origin_penetration: true,
            ..ShapeCastConfig::DEFAULT
        };
        let hit = self.query.cast_shape_predicate(
            &self.shape,
            feet + self.center,
            Quat::IDENTITY,
            dir,
            &config,
            &self.filter,
            self.others,
        )?;
        // Triangles are two-sided: make the normal face the capsule.
        let normal = hit.normal1.try_normalize()?;
        let normal = if normal.dot(*dir) > 0.0 { -normal } else { normal };
        // Stop early enough to keep the gap. (`ShapeCastConfig::target_distance`
        // should do this, but avian 0.3's `cast_shape` ignores it.)
        let towards = -normal.dot(*dir);
        if towards < 1e-4 {
            return None;
        }
        let distance = (hit.distance - SKIN / towards).max(-SKIN);
        (distance < length).then_some(Hit {
            entity: hit.entity,
            distance,
            point: hit.point1,
            normal,
        })
    }

    /// If the player was placed partly inside something, the nearest free spot
    /// above ([`lifted`]).
    fn unstick(&self, feet: Vec3) -> Vec3 {
        let free = |feet: &Vec3| {
            let inside = self.query.shape_intersections(&self.shape, *feet + self.center, Quat::IDENTITY, &self.filter);
            !inside.into_iter().any(self.others)
        };
        lifted(feet, free).unwrap_or(feet)
    }

    /// Moves up to `motion`, stopping at the first hit.
    fn sweep(&self, feet: Vec3, motion: Vec3) -> (Vec3, Option<Hit>) {
        match self.cast(feet, motion) {
            Some(hit) => (feet + motion.normalize() * hit.distance.max(0.0), Some(hit)),
            None => (feet + motion, None),
        }
    }

    /// Can we stand on this? On the edge of a step the capsule reports a
    /// tilted normal, so ask the surface just behind the edge instead.
    fn walkable(&self, hit: &Hit) -> bool {
        if hit.normal.y >= self.min_ground_y {
            return true;
        }
        if hit.normal.y <= 0.01 {
            return false;
        }
        let inwards = -Vec3::new(hit.normal.x, 0.0, hit.normal.z).normalize_or_zero();
        let origin = hit.point + inwards * 0.02 + Vec3::Y * 0.1;
        self.query
            .cast_ray_predicate(origin, Dir3::NEG_Y, 0.15, true, &self.filter, self.others)
            .is_some_and(|ray| ray.normal.y.abs() >= self.min_ground_y)
    }

    /// Moves along surfaces. On the ground, anything too steep to walk on is
    /// treated as a vertical wall so it can't be climbed.
    fn slide(&self, mut feet: Vec3, motion: Vec3, velocity: &mut Vec3, grounded: bool) -> Vec3 {
        let mut left = motion;
        let mut previous: Option<Vec3> = None;
        for _ in 0..4 {
            if left.length_squared() < 1e-10 {
                break;
            }
            let (to, hit) = self.sweep(feet, left);
            let Some(hit) = hit else {
                return to;
            };
            left -= to - feet;
            feet = to;

            let mut normal = hit.normal;
            if grounded && normal.y < self.min_ground_y {
                normal = Vec3::new(normal.x, 0.0, normal.z).try_normalize().unwrap_or(normal);
            }
            left = left.reject_from_normalized(normal);
            // Between two different surfaces: only move along the crease.
            if let Some(crease) = previous
                .filter(|previous| left.dot(*previous) < 0.0)
                .and_then(|previous| previous.cross(normal).try_normalize())
            {
                left = left.project_onto_normalized(crease);
            }
            previous = Some(normal);
            self.touched.borrow_mut().push(hit);
            // Back off a hair, or moving along the surface hits it again.
            feet += normal * SKIN * 0.1;
            if velocity.y > 0.0 && normal.y < -0.1 {
                velocity.y = 0.0; // bumped the ceiling
            }
        }
        feet
    }

    fn step(&self, feet: Vec3, motion: &mut CharacterMotion, dt: f32) -> Vec3 {
        motion.floor = None;
        if !motion.grounded {
            motion.velocity.y -= self.gravity * dt;
            let wanted = motion.velocity * dt;
            let mut feet = self.slide(feet, wanted, &mut motion.velocity, false);
            if motion.velocity.y <= 0.0 {
                if let Some(hit) = self.cast(feet, Vec3::NEG_Y * SKIN * 2.0) {
                    if self.walkable(&hit) {
                        feet.y -= hit.distance;
                        motion.velocity.y = 0.0;
                        motion.grounded = true;
                        motion.floor = Some(Floor::of(&hit));
                        // Landed on it.
                        self.touched.borrow_mut().push(hit);
                    }
                }
            }
            return feet;
        }

        motion.velocity.y = 0.0;
        let wanted = motion.velocity * dt;
        let mut to = self.slide(feet, wanted, &mut motion.velocity, true);

        // Blocked: try the same move from one step higher.
        let progress = |to: Vec3| (to - feet).dot(wanted.normalize_or_zero());
        if progress(to) < wanted.length() * 0.95 {
            let (raised, _) = self.sweep(feet, Vec3::Y * self.step_height);
            let over = self.slide(raised, wanted, &mut motion.velocity, true);
            let drop = Vec3::NEG_Y * (raised.y - feet.y + SKIN);
            let (landed, hit) = self.sweep(over, drop);
            // The round base touches an edge before the feet reach it, so check
            // the edge's height, not just how far the feet went up.
            let low_enough = |h: &Hit| h.point.y <= feet.y + self.step_height;
            if progress(landed) > progress(to) + 1e-4
                && hit.is_some_and(|h| low_enough(&h) && self.walkable(&h))
            {
                to = landed;
            }
        }

        // Stay on the ground going down slopes and steps.
        match self.cast(to, Vec3::NEG_Y * self.step_height) {
            Some(hit) if self.walkable(&hit) => {
                to.y -= hit.distance;
                motion.floor = Some(Floor::of(&hit));
            }
            _ => motion.grounded = false,
        }
        to
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::{
        level::{spawn_object, LevelObject, LevelObjectData, ObjectKind, Shape},
        physics::{PhysicsProp, WorldCollider},
        testing::{floor, run, solid, test_app},
    };

    /// The way the pawns are told to walk each frame, as game code would with
    /// `motion.add_input` (the engine reads no keys).
    #[derive(Resource, Default)]
    struct Walking(Vec3);

    fn walk_on(walking: Res<Walking>, mut pawns: Query<&mut Pawn>) {
        for mut pawn in &mut pawns {
            pawn.movement += walking.0;
        }
    }

    /// A 40 m floor, the given boxes (size, transform) and a player at the
    /// origin facing -Z, running the real physics and player plugins.
    fn play(boxes: &[([f32; 3], Transform)]) -> (App, Entity) {
        play_from(0.0, boxes)
    }

    fn play_from(height: f32, boxes: &[([f32; 3], Transform)]) -> (App, Entity) {
        let (mut app, player) = build(60.0, height, boxes);
        run(&mut app, 0.5);
        (app, player)
    }

    fn build(fps: f64, height: f32, boxes: &[([f32; 3], Transform)]) -> (App, Entity) {
        let mut app = test_app(fps);
        app.init_resource::<Walking>().add_systems(Update, walk_on.in_set(PlaySet::Actors));
        spawn_object(app.world_mut(), &floor());
        for (size, transform) in boxes {
            let shape = Shape::Cuboid { size: *size };
            spawn_object(app.world_mut(), &solid(shape, *transform));
        }
        let player = Transform::from_xyz(0.0, height, 0.0);
        let player = LevelObjectData::new("Player", player, ObjectKind::Player);
        let player = spawn_object(app.world_mut(), &player);
        (app, player)
    }

    /// Forward (-Z) at full speed for that long.
    fn walk(app: &mut App, seconds: f32) {
        app.world_mut().resource_mut::<Walking>().0 = Vec3::NEG_Z;
        run(app, seconds);
        app.world_mut().resource_mut::<Walking>().0 = Vec3::ZERO;
    }

    fn feet(app: &App, player: Entity) -> Vec3 {
        app.world().get::<Transform>(player).unwrap().translation
    }

    fn grounded(app: &App, player: Entity) -> bool {
        app.world().get::<CharacterMotion>(player).unwrap().grounded
    }

    /// `movement.floor`: what it stands on, with what that's made of; none in the air, for
    /// what isn't a character, and once what it stood on is removed.
    #[test]
    fn a_character_tells_the_floor_it_stands_on_and_what_its_made_of() {
        use crate::{
            actor::{ActorContext, DataAssets},
            physics::material::{given, DEFAULT_SURFACE},
        };
        let mut app = test_app(60.0);
        let carpet = "Physics/Carpet.physmat.ron";
        app.world_mut().resource_mut::<DataAssets>().read_instead(given(&[(carpet, "(friction: 0.9, surface: \"Carpet\")")]));
        app.init_resource::<Walking>().add_systems(Update, walk_on.in_set(PlaySet::Actors));
        let ground = spawn_object(app.world_mut(), &floor());
        let mut rug = solid(Shape::Cuboid { size: [4.0, 0.1, 4.0] }, Transform::from_xyz(0.0, 0.05, -6.0));
        rug.collision.physics_material = carpet.into();
        rug.tags = vec!["Soft".into()];
        let rug = spawn_object(app.world_mut(), &rug);
        let player = spawn_object(app.world_mut(), &LevelObjectData::new("Player", Transform::IDENTITY, ObjectKind::Player));
        let floor_of = |app: &mut App, of: Entity| {
            let mut ctx = ActorContext { ecs: app.world_mut(), entity: player };
            ctx.movement().floor_of(of)
        };
        assert_eq!(floor_of(&mut app, player), None, "before it first moved");
        run(&mut app, 0.5);
        let on = floor_of(&mut app, player).expect("it stands on the floor");
        assert_eq!((on.object, on.physics_material.as_str(), on.surface.as_str(), on.distance), (ground, "", DEFAULT_SURFACE, 0.0));
        assert!(on.normal.abs_diff_eq(Vec3::Y, 1e-3) && on.point.y.abs() < 0.01, "{on:?}");

        // Onto the rug, a step up.
        walk(&mut app, 1.5);
        let mut ctx = ActorContext { ecs: app.world_mut(), entity: player };
        let on = ctx.movement().floor().expect("it stands on the rug");
        assert_eq!((on.object, on.physics_material.as_str(), on.surface.as_str()), (rug, carpet, "Carpet"));
        assert_eq!(on.tags, ["Soft"]);
        assert!((on.point.y - 0.1).abs() < 0.01, "on its top: {on:?}");
        assert_eq!(ctx.movement().floor_of(rug), None, "it isn't a character");

        // In the air.
        app.world_mut().get_mut::<Pawn>(player).unwrap().jump = true;
        run(&mut app, 0.1);
        assert!(!grounded(&app, player));
        assert_eq!(floor_of(&mut app, player), None, "jumping");
        run(&mut app, 1.0);
        assert_eq!(floor_of(&mut app, player).map(|on| on.object), Some(rug), "landed on it again");

        // What it stood on removed: none until its movement finds the floor under it.
        let mut ctx = ActorContext { ecs: app.world_mut(), entity: player };
        ctx.world().despawn(rug);
        assert_eq!(ctx.movement().floor(), None, "the rug is gone");
        run(&mut app, 0.5);
        assert_eq!(floor_of(&mut app, player).map(|on| on.object), Some(ground));
    }

    #[test]
    fn walks_on_the_floor_at_walk_speed() {
        let (mut app, player) = play(&[]);
        assert!(grounded(&app, player));
        walk(&mut app, 1.0);
        let at = feet(&app, player);
        assert!((at.z + 4.0).abs() < 0.2 && at.y.abs() < 0.05, "{at}");
    }

    /// `movement.velocity`: how fast it went, as far as it got: along a wall it
    /// walks into at an angle, nothing into it; zero standing still.
    #[test]
    fn its_velocity_is_how_far_it_went() {
        let velocity = |app: &mut App, player| crate::actor::ActorContext { ecs: app.world_mut(), entity: player }.movement().velocity();
        let wall = ([8.0, 3.0, 1.0], Transform::from_xyz(0.0, 1.5, -2.5));
        let (mut app, player) = play(&[wall]);
        assert!(velocity(&mut app, player).length() < 0.01, "standing");
        app.world_mut().resource_mut::<Walking>().0 = Vec3::NEG_Z;
        run(&mut app, 0.2);
        let free = velocity(&mut app, player);
        assert!(free.abs_diff_eq(Vec3::NEG_Z * 4.0, 0.05), "{free}");
        run(&mut app, 1.0);
        let blocked = velocity(&mut app, player);
        assert!(blocked.length() < 0.05, "into the wall: {blocked}");
        // At 45 degrees, it slides along it at the part of its speed along it.
        app.world_mut().resource_mut::<Walking>().0 = Quat::from_rotation_y(std::f32::consts::FRAC_PI_4) * Vec3::NEG_Z;
        run(&mut app, 0.2);
        let along = velocity(&mut app, player);
        assert!((along.x + 4.0 * std::f32::consts::FRAC_1_SQRT_2).abs() < 0.1 && along.z.abs() < 0.05, "{along}");
        app.world_mut().resource_mut::<Walking>().0 = Vec3::ZERO;
        run(&mut app, 0.1);
        assert!(velocity(&mut app, player).length() < 0.01, "stopped");
        let not_one = app.world_mut().spawn_empty().id();
        assert_eq!(crate::actor::ActorContext { ecs: app.world_mut(), entity: player }.movement().velocity_of(not_one), Vec3::ZERO);
    }

    #[test]
    fn starting_near_the_floor_ends_up_standing_on_it() {
        for start in [-0.3, -0.1, -0.02, 0.0, 0.005, 0.02, 0.5] {
            let (mut app, player) = play_from(start, &[]);
            run(&mut app, 1.0);
            let at = feet(&app, player);
            assert!(grounded(&app, player) && at.y.abs() < 0.005, "from {start}: {at}");
            walk(&mut app, 0.5);
            let at = feet(&app, player);
            assert!(at.y.abs() < 0.005 && at.z < -1.5, "from {start}: {at}");
        }
    }

    #[test]
    fn never_sinks_into_the_floor_at_any_frame_rate() {
        for fps in [10.0, 20.0, 27.0, 38.0, 60.0, 144.0, 400.0] {
            let (mut app, player) = build(fps, 0.0, &[]);
            // Stop, then press Play like in the editor.
            for mode in [EngineMode::Editing, EngineMode::Playing] {
                app.world_mut().resource_mut::<NextState<EngineMode>>().set(mode);
                if mode == EngineMode::Editing {
                    run(&mut app, 0.1);
                }
            }
            for frame in 0..(fps as u32) {
                app.update();
                let at = feet(&app, player);
                assert!(at.y.abs() < 0.005, "{fps} fps, frame {frame}: {at}");
            }
            assert!(grounded(&app, player), "{fps} fps");
        }
    }

    #[test]
    fn walls_stop_and_deflect() {
        // Front face at z = -2.
        let wall = ([8.0, 3.0, 1.0], Transform::from_xyz(0.0, 1.5, -2.5));
        let (mut app, player) = play(&[wall]);
        walk(&mut app, 2.0);
        let at = feet(&app, player);
        assert!((at.z + 1.6).abs() < 0.05 && at.x.abs() < 0.05, "{at}");

        // Walking into it at 45 degrees slides along it.
        let slanted = Quat::from_rotation_y(std::f32::consts::FRAC_PI_4) * Vec3::NEG_Z;
        app.world_mut().resource_mut::<Walking>().0 = slanted;
        run(&mut app, 0.5);
        app.world_mut().resource_mut::<Walking>().0 = Vec3::ZERO;
        let at = feet(&app, player);
        assert!(at.x < -1.0 && (at.z + 1.6).abs() < 0.05, "{at}");
    }

    /// A wall whose filter ignores characters (or that the player's ignores) is
    /// walked through; one that overlaps them too; a Solid one stops them.
    #[test]
    fn walls_that_dont_block_characters_are_walked_through() {
        use crate::collision::{CollisionFilter, CollisionResponse, ObjectCollision, CHARACTER};
        let (mut app, player) = build(60.0, 0.0, &[]);
        let wall = |z: f32, collision: ObjectCollision| LevelObjectData {
            collision,
            ..solid(Shape::Cuboid { size: [8.0, 3.0, 1.0] }, Transform::from_xyz(0.0, 1.5, z))
        };
        let own = |response| ObjectCollision {
            filter: CollisionFilter::CUSTOM.into(),
            custom: Some(CollisionFilter::new("", "Static").with(CHARACTER, response)),
            ..default()
        };
        spawn_object(app.world_mut(), &wall(-2.5, own(CollisionResponse::Ignore)));
        spawn_object(app.world_mut(), &wall(-5.5, own(CollisionResponse::Overlap)));
        spawn_object(app.world_mut(), &wall(-8.5, ObjectCollision::default()));
        run(&mut app, 0.5);
        walk(&mut app, 3.0);
        let at = feet(&app, player);
        assert!((at.z + 7.6).abs() < 0.05, "through the first two, stopped by the third: {at}");
    }

    #[test]
    fn corners_hold_without_jitter() {
        // Two walls meeting in a V straight ahead.
        let wall = |angle: f32| {
            let rotation = Quat::from_rotation_y(angle.to_radians());
            let x = if angle > 0.0 { -2.0 } else { 2.0 };
            ([6.0, 3.0, 0.5], Transform::from_xyz(x, 1.5, -2.5).with_rotation(rotation))
        };
        let (mut app, player) = play(&[wall(45.0), wall(-45.0)]);
        walk(&mut app, 2.0);
        let at = feet(&app, player);
        walk(&mut app, 1.0);
        let later = feet(&app, player);
        assert!(at.z > -4.5 && at.x.abs() < 0.1, "{at}");
        assert!(later.distance(at) < 0.02 && grounded(&app, player), "{at} -> {later}");
    }

    #[test]
    fn climbs_low_steps_but_not_high_ones() {
        let block = |height: f32| ([4.0, height, 4.0], Transform::from_xyz(0.0, height / 2.0, -4.0));
        let (mut app, player) = play(&[block(0.3)]);
        walk(&mut app, 1.0);
        let at = feet(&app, player);
        assert!((at.y - 0.3).abs() < 0.05 && at.z < -3.0, "{at}");
        // ...and back down the far side.
        walk(&mut app, 1.0);
        let at = feet(&app, player);
        assert!(at.y.abs() < 0.05 && at.z < -6.5 && grounded(&app, player), "{at}");

        let (mut app, player) = play(&[block(0.45)]);
        walk(&mut app, 2.0);
        let at = feet(&app, player);
        assert!(at.y < 0.05 && at.z > -1.7, "{at}");
    }

    #[test]
    fn walks_gentle_slopes_but_not_steep_ones() {
        // The ramp's top surface passes through (0, 0, -2) and rises towards -Z.
        let ramp = |degrees: f32| {
            let rotation = Quat::from_rotation_x(degrees.to_radians());
            let center = Vec3::new(0.0, 0.0, -2.0) + rotation * Vec3::new(0.0, -0.5, 0.0);
            ([4.0, 1.0, 16.0], Transform::from_translation(center).with_rotation(rotation))
        };
        let (mut app, player) = play(&[ramp(30.0)]);
        walk(&mut app, 1.5);
        let at = feet(&app, player);
        assert!(at.y > 1.5 && grounded(&app, player), "{at}");
        // Standing still doesn't slide back down.
        run(&mut app, 0.5);
        assert!(feet(&app, player).distance(at) < 0.1);

        let (mut app, player) = play(&[ramp(60.0)]);
        walk(&mut app, 1.5);
        let at = feet(&app, player);
        assert!(at.y < 0.1, "{at}");
    }

    #[test]
    fn jumps_to_jump_height_and_lands() {
        let (mut app, player) = play(&[]);
        app.world_mut().get_mut::<Pawn>(player).unwrap().jump = true;
        let mut top = 0.0_f32;
        for _ in 0..60 {
            app.update();
            top = top.max(feet(&app, player).y);
        }
        assert!((top - 1.2).abs() < 0.12, "{top}");
        assert!(grounded(&app, player) && feet(&app, player).y.abs() < 0.05);
    }

    fn add_crate(app: &mut App, size: f32, mass: f32, at: Vec3) -> Entity {
        let kind = ObjectKind::Primitive {
            shape: Shape::Cuboid { size: [1.0; 3] },
            color: [1.0; 4],
            texture: None,
            vertex_color_is_lighting: true,
            glow: false,
            glow_brightness: 1.0,
        };
        // Sized by scale, to cover that too.
        let transform = Transform::from_translation(at).with_scale(Vec3::splat(size));
        let data = LevelObjectData::new("Crate", transform, kind).with_physics(mass);
        spawn_object(app.world_mut(), &data)
    }

    #[test]
    fn pushes_light_crates_but_not_heavy_ones() {
        let (mut app, player) = build(60.0, 0.0, &[]);
        let crate_ = add_crate(&mut app, 0.8, 30.0, Vec3::new(0.0, 0.4, -1.5));
        run(&mut app, 0.5);
        walk(&mut app, 2.0);
        let (at, pushed) = (feet(&app, player), feet(&app, crate_));
        assert!(pushed.z < -4.0 && (pushed.y - 0.4).abs() < 0.03, "crate {pushed}");
        assert!(at.z - pushed.z > 0.75 && at.y.abs() < 0.01, "player {at}, crate {pushed}");
        // Friction stops it.
        run(&mut app, 1.0);
        let rest = feet(&app, crate_);
        run(&mut app, 0.5);
        assert!(feet(&app, crate_).distance(rest) < 0.01);

        let (mut app, player) = build(60.0, 0.0, &[]);
        let crate_ = add_crate(&mut app, 0.8, 500.0, Vec3::new(0.0, 0.4, -1.5));
        run(&mut app, 0.5);
        walk(&mut app, 2.0);
        assert!((feet(&app, crate_).z + 1.5).abs() < 0.02);
        assert!((feet(&app, player).z + 0.7).abs() < 0.05);
    }

    #[test]
    fn crates_fall_stack_and_block_the_way_down() {
        let (mut app, player) = build(60.0, 0.0, &[]);
        let low = add_crate(&mut app, 0.8, 30.0, Vec3::new(5.0, 2.0, 0.0));
        let high = add_crate(&mut app, 0.8, 30.0, Vec3::new(5.1, 3.5, 0.0));
        // This one lands on the player's head.
        let on_head = add_crate(&mut app, 0.8, 30.0, Vec3::new(0.0, 3.5, 0.0));
        run(&mut app, 3.0);
        let (low, high) = (feet(&app, low), feet(&app, high));
        assert!((low.y - 0.4).abs() < 0.03 && (high.y - 1.2).abs() < 0.05, "{low} {high}");
        let (at, fallen) = (feet(&app, player), feet(&app, on_head));
        let beside = fallen.with_y(0.0).distance(at.with_y(0.0)) > 0.7;
        assert!(fallen.y > 2.1 || beside, "player {at}, crate {fallen}");
        assert!(at.length() < 0.01, "{at}");
    }

    #[test]
    fn barrels_stand_until_pushed() {
        for (x, height) in [(3.0, 0.5), (-4.4, 0.5), (6.1, 0.8)] {
            let (mut app, _) = build(60.0, 0.0, &[]);
            let kind = ObjectKind::Primitive {
                shape: Shape::Cylinder { radius: 0.35, height: 1.0 },
                color: [1.0; 4],
                texture: None,
                vertex_color_is_lighting: true,
                glow: false,
                glow_brightness: 1.0,
            };
            let at = Transform::from_xyz(x, height, 3.5);
            let data = LevelObjectData::new("Barrel", at, kind).with_physics(40.0);
            let barrel = spawn_object(app.world_mut(), &data);
            run(&mut app, 4.0);
            let t = *app.world().get::<Transform>(barrel).unwrap();
            assert!(t.up().y > 0.999 && (t.translation.y - 0.5).abs() < 0.02, "{t:?}");
            assert!((t.translation.x - x).abs() < 0.02, "{t:?}");
        }
    }

    /// Swaps the floor for a glTF model that is still loading.
    fn floor_still_loading(app: &mut App) -> Entity {
        let world = app.world_mut();
        // A handle whose scene is never filled in.
        let scene = world.resource::<Assets<Scene>>().reserve_handle();
        let floor = world
            .query_filtered::<Entity, (With<Mesh3d>, With<LevelObject>)>()
            .single(world)
            .unwrap();
        world.despawn(floor);
        let kind = ObjectKind::Model {
            path: "floor.glb".into(),
            animated: false,
            autoplay: None,
        };
        world
            .spawn((Transform::default(), LevelObject(kind), SceneRoot(scene)))
            .id()
    }

    #[test]
    fn waits_for_models_that_are_still_loading() {
        let (mut app, player) = build(60.0, 0.0, &[]);
        let floor = floor_still_loading(&mut app);
        let start = Vec3::new(3.0, 0.4, 0.0);
        let crate_ = add_crate(&mut app, 0.8, 30.0, start);
        run(&mut app, 1.0);
        assert_eq!(feet(&app, player), Vec3::ZERO);
        assert_eq!(feet(&app, crate_), start);

        // The scene arrives.
        let world = app.world_mut();
        let mesh: Mesh = Shape::Plane { size: [40.0; 2], subdivisions: 9 }.mesh();
        let mesh = world.resource_mut::<Assets<Mesh>>().add(mesh);
        world.spawn((Mesh3d(mesh), ChildOf(floor)));
        run(&mut app, 1.0);
        assert!(grounded(&app, player) && feet(&app, player).y.abs() < 0.005);
        assert!(feet(&app, crate_).distance(start) < 0.02);
    }

    #[test]
    fn a_model_that_never_loads_does_not_block_play() {
        let (mut app, player) = build(60.0, 0.5, &[]);
        let kind = ObjectKind::Model {
            path: "does_not_exist.glb".into(),
            animated: false,
            autoplay: None,
        };
        let data = LevelObjectData::new("Missing", Transform::IDENTITY, kind);
        spawn_object(app.world_mut(), &data);
        // Loading happens on other threads, in real time.
        for _ in 0..200 {
            app.update();
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(grounded(&app, player));
    }

    #[test]
    fn flat_objects_with_physics_stay_solid() {
        let (mut app, player) = build(60.0, 0.0, &[]);
        let world = app.world_mut();
        let floor = world
            .query_filtered::<Entity, (With<Mesh3d>, With<LevelObject>)>()
            .single(world)
            .unwrap();
        world.entity_mut(floor).insert(PhysicsProp::default());
        run(&mut app, 1.0);
        assert!(grounded(&app, player) && feet(&app, player).y.abs() < 0.005);
    }

    #[test]
    fn low_frame_rates_do_not_slow_the_player_down() {
        for fps in [5.0, 10.0, 60.0] {
            let (mut app, player) = build(fps, 0.0, &[]);
            for _ in 0..(fps as u32) {
                app.update();
            }
            app.world_mut().resource_mut::<Walking>().0 = Vec3::NEG_Z;
            for _ in 0..(fps as u32 * 2) {
                app.update();
            }
            let z = feet(&app, player).z;
            assert!((z + 8.0).abs() < 0.1, "{fps} fps: {z}");
        }
    }

    #[test]
    fn stopping_puts_props_back() {
        let (mut app, _) = build(60.0, 0.0, &[]);
        let start = Vec3::new(0.0, 2.0, -1.5);
        let crate_ = add_crate(&mut app, 0.8, 30.0, start);
        run(&mut app, 1.0);
        walk(&mut app, 1.0);
        assert!(feet(&app, crate_).distance(start) > 1.0);
        app.world_mut()
            .resource_mut::<NextState<EngineMode>>()
            .set(EngineMode::Editing);
        run(&mut app, 0.1);
        let back = *app.world().get::<Transform>(crate_).unwrap();
        assert_eq!(back, Transform::from_translation(start).with_scale(Vec3::splat(0.8)));
        let world = app.world_mut();
        assert_eq!(world.query::<&RigidBody>().iter(world).count(), 0);
    }

    #[test]
    fn stopping_restores_the_player_and_removes_colliders() {
        let (mut app, player) = play(&[]);
        walk(&mut app, 0.5);
        assert!(feet(&app, player).z < -1.0);
        app.world_mut()
            .resource_mut::<NextState<EngineMode>>()
            .set(EngineMode::Editing);
        run(&mut app, 0.1);
        assert_eq!(feet(&app, player), Vec3::ZERO);
        let world = app.world_mut();
        assert_eq!(world.query::<&WorldCollider>().iter(world).count(), 0);
    }
}
