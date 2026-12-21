//! Putting an object somewhere else at once, with what moves it: the body physics
//! moves, or a character's own movement. Game code: `transform.teleport`. Unreal:
//! `AActor::SetActorTransform` with an `ETeleportType`.
//!
//! The editor's tools hold what they drag ([`set_object_held`]), so that neither
//! moves it away from under the mouse. Game code can't ask for that nor see it, as
//! with [`set_held`](crate::pause::set_held): a game stands something still itself.

use avian3d::prelude::{
    AngularVelocity, ExternalAngularImpulse, ExternalImpulse, LinearVelocity, Position, RigidBody, Rotation, TransformInterpolation, WakeUpBody,
};
use bevy::{ecs::entity_disabling::Disabled, prelude::*};

use crate::{
    actor::{set_attached_place, world_transform},
    character::{Character, CharacterMotion, Pawn},
    physics::{fit_body, put_before_its_body, PropBody, PropState},
    EngineMode,
};

/// Held by a tool: physics and the character movement leave it where it is.
#[derive(Component, Clone, Copy, Debug)]
pub struct ObjectHeld;

/// Puts `object` at `to` (as its `Transform` is: from what it's attached to, if it
/// is) at once, with its body or its character's movement: see
/// [`transform.teleport`](crate::actor::group::TransformGroup::teleport). False if
/// it's gone, or `to` isn't a place (not a number).
pub fn teleport(world: &mut World, object: Entity, mut to: Transform, keep_velocity: bool) -> bool {
    let Some(now) = there(world, object).then(|| world.get::<Transform>(object).copied()).flatten() else { return false };
    if !(to.translation.is_finite() && to.rotation.is_finite() && to.scale.is_finite()) {
        return false;
    }
    // Physics takes no turn of another length (0: none).
    to.rotation = if to.rotation.length_squared() > 1e-6 { to.rotation.normalize() } else { Quat::IDENTITY };
    let same_turn = to.rotation.abs_diff_eq(now.rotation, 1e-5) || to.rotation.abs_diff_eq(-now.rotation, 1e-5);
    if world.get::<Character>(object).is_some() && !same_turn {
        // Upright, and looking the way it was turned. (Not for a place worked out from
        // where it was: one that turns to where it walks looks another way than its
        // body does.)
        let yaw = to.rotation.to_euler(EulerRot::YXZ).0;
        to.rotation = Quat::from_rotation_y(yaw);
        if let Some(mut pawn) = world.get_mut::<Pawn>(object) {
            pawn.yaw = yaw;
        }
    }
    world.entity_mut(object).insert(to);
    set_attached_place(world, object, to);
    if let Some(mut motion) = world.get_mut::<CharacterMotion>(object) {
        motion.was_put(keep_velocity);
    }
    if let Some(body) = body_of(world, object) {
        put_body(world, object, body, keep_velocity);
        if world.get::<ObjectHeld>(object).is_none() {
            fit_body(world, object);
        }
    } else {
        put_before_its_body(world, object, now, keep_velocity);
    }
    true
}

/// Holds `object` where it is, or lets it go on, from standing still: for tools that
/// move what's playing (the editor's). What physics moves falls no more and isn't
/// pushed, but pushes what it's moved into; a character doesn't walk or fall. Its
/// class goes on, and what it does by itself to its place counts. It's moved
/// meanwhile with [`teleport`]; another size is the body's once it's let go of.
/// Only while playing, and over when play stops. Unreal: what its editor does to
/// what's dragged in Simulate.
pub fn set_object_held(world: &mut World, object: Entity, held: bool) {
    let playing = world.get_resource::<State<EngineMode>>().is_some_and(|s| *s.get() == EngineMode::Playing);
    if held {
        if !playing || !there(world, object) || is_object_held(world, object) {
            return;
        }
        world.entity_mut(object).insert(ObjectHeld);
    } else if world.get_entity_mut(object).ok().and_then(|mut o| o.take::<ObjectHeld>()).is_none() {
        return;
    }
    if let Some(mut motion) = world.get_mut::<CharacterMotion>(object) {
        motion.was_put(false);
    }
    if let Some(mut pawn) = world.get_mut::<Pawn>(object) {
        pawn.jump = false; // asked for while it was held
    }
    if let Some(body) = body_of(world, object) {
        world.entity_mut(body).insert(if held { RigidBody::Kinematic } else { RigidBody::Dynamic });
        // Where it's seen, which is between two steps of physics.
        put_body(world, object, body, false);
        if !held {
            fit_body(world, object);
        }
    }
}

/// Whether a tool holds `object` ([`set_object_held`]).
pub fn is_object_held(world: &World, object: Entity) -> bool {
    world.get::<ObjectHeld>(object).is_some()
}

/// Whether `object` exists and the game hasn't destroyed it.
fn there(world: &World, object: Entity) -> bool {
    world.get_entity(object).is_ok_and(|o| !o.contains::<Disabled>())
}

/// The body physics moves `object` by.
fn body_of(world: &World, object: Entity) -> Option<Entity> {
    match world.get::<PropState>(object) {
        Some(PropState::Simulated(body)) if world.get::<PropBody>(*body).is_some() => Some(*body),
        _ => None,
    }
}

/// The body to where its object is now.
fn put_body(world: &mut World, object: Entity, body: Entity, keep_velocity: bool) {
    let at = world_transform(world, object);
    let mut entity = world.entity_mut(body);
    // Its picture is drawn between two steps of physics: not between where it was
    // and where it is. (Made anew, as what it remembers of them is its own.)
    entity.remove_with_requires::<TransformInterpolation>();
    entity.insert((TransformInterpolation, at.with_scale(Vec3::ONE), Position(at.translation), Rotation(at.rotation)));
    if !keep_velocity {
        stand_still(world, body);
    }
    WakeUpBody(body).apply(world);
}

/// No speed, no spin, and nothing it was pushed with that's still to come.
fn stand_still(world: &mut World, body: Entity) {
    let mut entity = world.entity_mut(body);
    entity.insert((LinearVelocity::ZERO, AngularVelocity::ZERO));
    if let Some(mut impulse) = entity.get_mut::<ExternalImpulse>() {
        impulse.clear();
    }
    if let Some(mut impulse) = entity.get_mut::<ExternalAngularImpulse>() {
        impulse.clear();
    }
    WakeUpBody(body).apply(world);
}

#[cfg(test)]
mod tests {
    use avian3d::prelude::Sleeping;

    use super::*;
    use crate::{
        actor::ActorContext,
        level::{spawn_object, LevelObjectData, ObjectKind, Shape},
        pause::{set_held, set_paused},
        physics::PhysicsProp,
        testing::{floor, run, solid, stop, test_app},
    };

    fn cube(at: Vec3, physics: Option<PhysicsProp>) -> LevelObjectData {
        LevelObjectData { physics, ..solid(Shape::Cuboid { size: [1.0; 3] }, Transform::from_translation(at)) }
    }

    fn crate_at(app: &mut App, at: Vec3) -> Entity {
        spawn_object(app.world_mut(), &cube(at, Some(PhysicsProp::default())))
    }

    /// A floor, played long enough to stand on.
    fn game() -> App {
        let mut app = test_app(60.0);
        spawn_object(app.world_mut(), &floor());
        run(&mut app, 0.2);
        app
    }

    fn place(app: &App, object: Entity) -> Vec3 {
        app.world().get::<Transform>(object).unwrap().translation
    }

    /// On the floor there, if not quite below (it can come down on an edge).
    fn landed_at(app: &App, object: Entity, x: f32) -> bool {
        let at = place(app, object);
        (at.y - 0.5).abs() < 0.02 && at.with_y(0.0).distance(Vec3::X * x) < 0.3
    }

    fn asleep(app: &App, object: Entity) -> bool {
        app.world().get::<Sleeping>(body_of(app.world(), object).unwrap()).is_some()
    }

    fn velocity(app: &App, object: Entity) -> Vec3 {
        app.world().get::<LinearVelocity>(body_of(app.world(), object).unwrap()).unwrap().0
    }

    fn go(app: &mut App, object: Entity, to: Vec3, keep_velocity: bool) -> bool {
        let to = app.world().get::<Transform>(object).map_or_else(default, |t| t.with_translation(to));
        let mut ctx = ActorContext { ecs: app.world_mut(), entity: object };
        ctx.transform().teleport(object, to, keep_velocity)
    }

    #[test]
    fn a_body_goes_on_from_where_it_was_put() {
        let mut app = game();
        let thing = crate_at(&mut app, Vec3::new(0.0, 8.0, 0.0));
        run(&mut app, 0.5);
        let falling = velocity(&app, thing).y;
        assert!(falling < -2.0, "{falling}");

        // Through a portal: as fast as it was.
        assert!(go(&mut app, thing, Vec3::new(5.0, 10.0, 0.0), true));
        assert_eq!(velocity(&app, thing).y, falling);
        app.update();
        let at = place(&app, thing);
        assert!(at.distance(Vec3::new(5.0, 10.0, 0.0)) < 0.3, "not put back where it was, nor in between: {at}");
        run(&mut app, 0.2);
        assert!(velocity(&app, thing).y < falling, "goes on falling");

        // Back to a checkpoint: from standing still.
        assert!(go(&mut app, thing, Vec3::new(-5.0, 2.0, 0.0), false));
        app.update();
        assert!(velocity(&app, thing).y > -0.5 && place(&app, thing).distance(Vec3::new(-5.0, 2.0, 0.0)) < 0.1);
        run(&mut app, 2.0);
        assert!(landed_at(&app, thing, -5.0), "landed: {}", place(&app, thing));

        // Not a place, or gone.
        assert!(!go(&mut app, thing, Vec3::NAN, false));
        assert!(!go(&mut app, Entity::PLACEHOLDER, Vec3::ZERO, false));
        stop(&mut app);
        assert_eq!(place(&app, thing), Vec3::new(0.0, 8.0, 0.0));
    }

    /// At every frame rate, so with no step of physics in a frame and with several.
    #[test]
    fn its_never_drawn_between_the_two_places() {
        for fps in [20.0, 60.0, 64.0, 240.0] {
            let mut app = test_app(fps);
            spawn_object(app.world_mut(), &floor());
            let thing = spawn_object(app.world_mut(), &cube(Vec3::new(0.0, 5.0, 0.0), Some(PhysicsProp { start_speed: [3.0, 0.0, 0.0], ..default() })));
            for _ in 0..(fps * 0.3) as u32 {
                app.update();
            }
            go(&mut app, thing, Vec3::new(0.0, 30.0, 0.0), true);
            for _ in 0..(fps * 0.2) as u32 {
                app.update();
                assert!(place(&app, thing).y > 25.0, "{fps} fps: {}", place(&app, thing));
            }
        }
    }

    #[test]
    fn what_sleeps_wakes_and_what_lay_on_it() {
        let mut app = game();
        let table = solid(Shape::Cuboid { size: [2.0, 1.0, 2.0] }, Transform::from_xyz(0.0, 0.5, 0.0));
        let table = spawn_object(app.world_mut(), &table);
        let cup = crate_at(&mut app, Vec3::new(0.0, 1.5, 0.0));
        let other = crate_at(&mut app, Vec3::new(8.0, 0.5, 0.0));
        run(&mut app, 2.0);
        assert_eq!((asleep(&app, cup), asleep(&app, other)), (true, true));
        go(&mut app, other, Vec3::new(8.0, 3.0, 0.0), false);
        run(&mut app, 1.0);
        assert!((place(&app, other).y - 0.5).abs() < 0.05, "fell again: {}", place(&app, other));

        // What isn't simulated takes its collider along: what lay on it falls.
        run(&mut app, 1.0);
        assert_eq!((asleep(&app, cup), asleep(&app, other)), (true, true), "again");
        go(&mut app, table, Vec3::new(-8.0, 0.5, 0.0), false);
        run(&mut app, 1.5);
        assert!((place(&app, cup).y - 0.5).abs() < 0.05, "fell: {}", place(&app, cup));

        // And what sleeps where it's put is pushed out of it.
        run(&mut app, 1.0);
        assert!(asleep(&app, other));
        go(&mut app, table, Vec3::new(9.2, 0.5, 0.0), false);
        run(&mut app, 1.5);
        assert!(place(&app, other).x < 7.85, "{}", place(&app, other));
    }

    /// Far below where it started isn't out of the level: it stays where it was
    /// put, and from there falls on.
    #[test]
    fn it_can_be_put_far_below_its_start() {
        let mut app = game();
        let cellar = Transform::from_xyz(0.0, -80.0, 0.0);
        spawn_object(app.world_mut(), &solid(Shape::Plane { size: [20.0; 2], subdivisions: 1 }, cellar));
        let thing = crate_at(&mut app, Vec3::new(0.0, 0.5, 5.0));
        let person = spawn_object(app.world_mut(), &LevelObjectData::new("Player", Transform::from_xyz(3.0, 0.0, 0.0), ObjectKind::Player));
        run(&mut app, 0.3);
        go(&mut app, thing, Vec3::new(0.0, -79.0, 5.0), false);
        go(&mut app, person, Vec3::new(3.0, -79.9, 0.0), false);
        run(&mut app, 1.0);
        assert!((place(&app, thing).y + 79.5).abs() < 0.1, "{}", place(&app, thing));
        assert!((place(&app, person).y + 80.0).abs() < 0.1, "{}", place(&app, person));
        // Off the cellar it falls on: nothing puts it back by itself.
        go(&mut app, thing, Vec3::new(100.0, -79.0, 5.0), false);
        run(&mut app, 4.0);
        assert!(place(&app, thing).y < -120.0 && place(&app, thing).x > 99.0, "{}", place(&app, thing));
    }

    #[test]
    fn a_character_stands_where_its_put_looking_the_way_its_turned() {
        let mut app = game();
        let person = spawn_object(app.world_mut(), &LevelObjectData::new("Player", Transform::IDENTITY, ObjectKind::Player));
        run(&mut app, 0.5);
        // Behind a wall, without being stopped by it; turned, and tilted, which it can't be.
        spawn_object(app.world_mut(), &cube(Vec3::new(0.0, 0.5, -2.0), None));
        let turn = Quat::from_euler(EulerRot::YXZ, 1.0, 0.4, 0.0);
        assert!(teleport(app.world_mut(), person, Transform::from_xyz(0.0, 0.0, -5.0).with_rotation(turn), false));
        run(&mut app, 0.5);
        assert!(place(&app, person).distance(Vec3::new(0.0, 0.0, -5.0)) < 0.05, "{}", place(&app, person));
        assert!((app.world().get::<Pawn>(person).unwrap().yaw - 1.0).abs() < 1e-4);
        let turned = app.world().get::<Transform>(person).unwrap().rotation;
        assert!(turned.angle_between(Quat::from_rotation_y(1.0)) < 1e-3, "{turned}");

        // Into a box: on top of it. Falling, it stands still again.
        go(&mut app, person, Vec3::new(0.0, 0.3, -2.0), false);
        run(&mut app, 0.5);
        assert!((place(&app, person).y - 1.0).abs() < 0.05, "{}", place(&app, person));
        go(&mut app, person, Vec3::new(6.0, 20.0, 0.0), false);
        run(&mut app, 0.5);
        let falling = app.world().get::<CharacterMotion>(person).unwrap().velocity.y;
        assert!(falling < -5.0);
        go(&mut app, person, Vec3::new(6.0, 20.0, 0.0), true);
        assert_eq!(app.world().get::<CharacterMotion>(person).unwrap().velocity.y, falling);
        go(&mut app, person, Vec3::new(6.0, 20.0, 0.0), false);
        assert_eq!(app.world().get::<CharacterMotion>(person).unwrap().velocity.y, 0.0);
    }

    #[test]
    fn whats_attached_stays_attached_at_its_new_place() {
        for lag in [0.0, 8.0] {
            let mut app = game();
            let tray = spawn_object(app.world_mut(), &cube(Vec3::new(2.0, 1.0, 0.0), None));
            let cup = spawn_object(app.world_mut(), &cube(Vec3::new(-8.0, 1.0, 0.0), None));
            let mut ctx = ActorContext { ecs: app.world_mut(), entity: tray };
            ctx.transform().attach(cup, tray, Transform::from_xyz(0.0, 1.0, 0.0));
            ctx.transform().set_attach_lag(cup, lag, lag);
            run(&mut app, 0.2);
            go(&mut app, cup, Vec3::new(0.0, 2.0, 1.0), false);
            run(&mut app, 0.5);
            assert!(place(&app, cup).distance(Vec3::new(0.0, 2.0, 1.0)) < 1e-3, "lag {lag}: {}", place(&app, cup));
            let seen = app.world().get::<GlobalTransform>(cup).unwrap().translation();
            assert!(seen.distance(Vec3::new(2.0, 3.0, 1.0)) < 1e-3, "lag {lag}: {seen}");
        }
    }

    #[test]
    fn another_size_is_the_bodys_too() {
        let mut app = game();
        let thing = crate_at(&mut app, Vec3::new(0.0, 0.5, 0.0));
        run(&mut app, 1.0);
        let big = Transform::from_xyz(0.0, 4.0, 0.0).with_scale(Vec3::splat(2.0));
        assert!(teleport(app.world_mut(), thing, big, false));
        run(&mut app, 2.0);
        assert!((place(&app, thing).y - 1.0).abs() < 0.05, "stands on its own half: {}", place(&app, thing));
        let body = body_of(app.world(), thing).unwrap();
        let mass = app.world().get::<avian3d::prelude::ComputedMass>(body).unwrap().value();
        assert!((mass - 30.0).abs() < 0.1, "weighs the same: {mass}");
        stop(&mut app);
        assert_eq!(*app.world().get::<Transform>(thing).unwrap(), Transform::from_xyz(0.0, 0.5, 0.0));
        let mut bodies = app.world_mut().query::<&PropBody>();
        assert_eq!(bodies.iter(app.world()).count(), 0);
    }

    /// Put somewhere else again before its new body is made.
    #[test]
    fn its_put_twice_in_a_frame_the_first_time_at_another_size() {
        let mut app = game();
        let cellar = Transform::from_xyz(0.0, -80.0, 0.0);
        spawn_object(app.world_mut(), &solid(Shape::Plane { size: [20.0; 2], subdivisions: 1 }, cellar));
        let thing = crate_at(&mut app, Vec3::new(0.0, 8.0, 0.0));
        run(&mut app, 0.5);
        let falling = velocity(&app, thing).y;
        assert!(falling < -2.0, "{falling}");
        for (size, keep_velocity) in [(2.0, false), (1.5, true)] {
            let at = |y: f32| Transform::from_xyz(0.0, y, 0.0).with_scale(Vec3::splat(size));
            let body = body_of(app.world(), thing).unwrap();
            app.world_mut().get_mut::<LinearVelocity>(body).unwrap().0.y = falling;
            assert!(teleport(app.world_mut(), thing, at(10.0), true));
            assert!(teleport(app.world_mut(), thing, at(-70.0), keep_velocity));
            app.update();
            let now = velocity(&app, thing).y;
            assert!(if keep_velocity { now <= falling } else { now > -0.5 }, "{keep_velocity}: {now}");
            run(&mut app, 2.0);
            let landed = place(&app, thing).y + 80.0;
            assert!((landed - size / 2.0).abs() < 0.05, "in the cellar, not back at its start: {landed}");
        }
        stop(&mut app);
        assert_eq!(*app.world().get::<Transform>(thing).unwrap(), Transform::from_xyz(0.0, 8.0, 0.0));
    }

    /// Made and put somewhere in the same frame: standing still, whatever it was to
    /// start with.
    #[test]
    fn its_put_before_it_has_a_body() {
        for keep_velocity in [true, false] {
            let mut app = game();
            let thrown = PhysicsProp { start_speed: [4.0, 0.0, 0.0], ..default() };
            let thing = spawn_object(app.world_mut(), &cube(Vec3::new(0.0, 8.0, 0.0), Some(thrown)));
            let mut ctx = ActorContext { ecs: app.world_mut(), entity: thing };
            ctx.physics().add_impulse(thing, Vec3::Z * 60.0, false);
            go(&mut app, thing, Vec3::new(0.0, 9.0, 0.0), keep_velocity);
            run(&mut app, 0.3);
            let sideways = velocity(&app, thing).with_y(0.0).length();
            assert_eq!(sideways > 3.0, keep_velocity, "{sideways}");
            assert!((8.0..9.0).contains(&place(&app, thing).y));

            // Put beside the floor before its body is made: its body starts there
            // and falls on, and Stop puts it back where it really started.
            let thing = crate_at(&mut app, Vec3::new(0.0, 0.5, 6.0));
            go(&mut app, thing, Vec3::new(100.0, 0.0, 0.0), keep_velocity);
            app.update();
            assert!(place(&app, thing).x > 99.0);
            run(&mut app, 2.0);
            assert!(place(&app, thing).y < -10.0 && place(&app, thing).x > 99.0, "{keep_velocity}: {}", place(&app, thing));
            let body = app.world().get::<PropState>(thing).and_then(|state| match state {
                PropState::Simulated(body) => Some(*body),
                _ => None,
            });
            let start = body.and_then(|body| app.world().get::<PropBody>(body)).map(|prop| prop.start.translation);
            assert_eq!(start, Some(Vec3::new(0.0, 0.5, 6.0)), "{keep_velocity}");
        }
    }

    /// Nothing solid is there for what sleeps to be pushed out of.
    #[test]
    fn what_isnt_solid_wakes_nothing() {
        let mut app = game();
        let ghost = spawn_object(app.world_mut(), &cube(Vec3::new(8.0, 0.5, 0.0), None));
        let thing = crate_at(&mut app, Vec3::new(0.0, 0.5, 0.0));
        let mut ctx = ActorContext { ecs: app.world_mut(), entity: ghost };
        ctx.physics().set_collision_enabled(ghost, false);
        run(&mut app, 2.0);
        assert!(asleep(&app, thing));
        go(&mut app, ghost, Vec3::new(0.3, 0.5, 0.0), false);
        for _ in 0..20 {
            app.update();
            assert!(asleep(&app, thing));
        }
    }

    #[test]
    fn whats_held_stays_where_its_put_and_goes_on_from_there() {
        let mut app = game();
        let thing = crate_at(&mut app, Vec3::new(0.0, 8.0, 0.0));
        let beside = crate_at(&mut app, Vec3::new(4.0, 0.5, 0.0));
        run(&mut app, 0.4);
        let here = place(&app, thing);
        set_object_held(app.world_mut(), thing, true);
        // The game pushes it all the same.
        let mut ctx = ActorContext { ecs: app.world_mut(), entity: thing };
        ctx.physics().set_velocity(thing, Vec3::X * 20.0);
        ctx.physics().add_impulse(thing, Vec3::X * 900.0, false);
        run(&mut app, 1.0);
        assert!(place(&app, thing).distance(here) < 1e-3, "{here} {}", place(&app, thing));

        // Moved into another, which sleeps: that one makes way, it doesn't.
        assert!(asleep(&app, beside));
        go(&mut app, thing, Vec3::new(3.3, 0.5, 0.0), false);
        run(&mut app, 1.0);
        assert!(place(&app, beside).x > 4.2, "{}", place(&app, beside));
        assert!(place(&app, thing).distance(Vec3::new(3.3, 0.5, 0.0)) < 1e-3);

        // Let go of in the air: falls from standing still, lands, sleeps.
        go(&mut app, thing, Vec3::new(-6.0, 2.0, 0.0), false);
        set_object_held(app.world_mut(), thing, false);
        assert!(!is_object_held(app.world(), thing));
        app.update();
        assert!(place(&app, thing).distance(Vec3::new(-6.0, 2.0, 0.0)) < 0.02, "{}", place(&app, thing));
        run(&mut app, 2.5);
        assert!(landed_at(&app, thing, -6.0), "{}", place(&app, thing));
        assert!(asleep(&app, thing));
    }

    #[test]
    fn another_size_while_held_is_the_bodys_once_let_go_of() {
        let mut app = game();
        let thing = crate_at(&mut app, Vec3::new(0.0, 0.5, 0.0));
        run(&mut app, 0.5);
        set_object_held(app.world_mut(), thing, true);
        let body = body_of(app.world(), thing);
        for size in [1.5, 2.0, 3.0] {
            teleport(app.world_mut(), thing, Transform::from_xyz(0.0, 4.0, 0.0).with_scale(Vec3::splat(size)), false);
            app.update();
            assert_eq!(body_of(app.world(), thing), body, "not made again for every frame of a drag");
        }
        set_object_held(app.world_mut(), thing, false);
        run(&mut app, 2.0);
        assert!((place(&app, thing).y - 1.5).abs() < 0.05, "{}", place(&app, thing));
    }

    /// Hanging until it's touched, it does so where it's put; its size changed too.
    #[test]
    fn what_hangs_until_touched_hangs_where_its_put() {
        let mut app = game();
        let waits = PhysicsProp { waits: true, ..default() };
        let thing = spawn_object(app.world_mut(), &cube(Vec3::new(0.0, 5.0, 0.0), Some(waits)));
        run(&mut app, 0.3);
        for size in [1.0, 2.0] {
            set_object_held(app.world_mut(), thing, true);
            teleport(app.world_mut(), thing, Transform::from_xyz(3.0, 6.0, 0.0).with_scale(Vec3::splat(size)), false);
            run(&mut app, 0.2);
            set_object_held(app.world_mut(), thing, false);
            run(&mut app, 1.0);
            assert!(place(&app, thing).distance(Vec3::new(3.0, 6.0, 0.0)) < 1e-3, "{}", place(&app, thing));
        }
    }

    #[test]
    fn a_held_character_neither_falls_nor_walks() {
        let mut app = game();
        let person = spawn_object(app.world_mut(), &LevelObjectData::new("Player", Transform::IDENTITY, ObjectKind::Player));
        run(&mut app, 0.5);
        set_object_held(app.world_mut(), person, true);
        go(&mut app, person, Vec3::new(2.0, 3.0, 0.0), false);
        let mut ctx = ActorContext { ecs: app.world_mut(), entity: person };
        ctx.nav().move_to(Vec3::new(9.0, 3.0, 0.0), 0.1);
        for _ in 0..90 {
            app.world_mut().get_mut::<Pawn>(person).unwrap().jump = true;
            app.update();
        }
        assert_eq!(place(&app, person), Vec3::new(2.0, 3.0, 0.0));
        set_object_held(app.world_mut(), person, false);
        app.update();
        assert!(place(&app, person).y < 3.0 + 1e-3, "no jump left over");
        run(&mut app, 2.5);
        assert!(place(&app, person).x > 8.5, "its move wasn't taken for blocked: {}", place(&app, person));
    }

    #[test]
    fn it_works_while_the_game_is_paused_and_ends_with_play() {
        for pause in [set_paused, set_held] {
            let mut app = game();
            let thing = crate_at(&mut app, Vec3::new(0.0, 8.0, 0.0));
            run(&mut app, 0.3);
            pause(app.world_mut(), true);
            run(&mut app, 0.1);
            set_object_held(app.world_mut(), thing, true);
            go(&mut app, thing, Vec3::new(4.0, 2.0, 0.0), false);
            run(&mut app, 0.2);
            assert_eq!(place(&app, thing), Vec3::new(4.0, 2.0, 0.0));
            set_object_held(app.world_mut(), thing, false);
            run(&mut app, 0.2);
            assert_eq!(place(&app, thing), Vec3::new(4.0, 2.0, 0.0), "still paused");
            pause(app.world_mut(), false);
            run(&mut app, 2.0);
            assert!(place(&app, thing).distance(Vec3::new(4.0, 0.5, 0.0)) < 0.05, "{}", place(&app, thing));

            // Held as play stops, also one the game destroyed: free in the next.
            set_object_held(app.world_mut(), thing, true);
            app.world_mut().entity_mut(thing).insert(Disabled); // what `world.despawn` does
            app.update();
            assert!(!go(&mut app, thing, Vec3::ZERO, false), "it's gone");
            stop(&mut app);
            assert!(!is_object_held(app.world(), thing));
            assert_eq!(place(&app, thing), Vec3::new(0.0, 8.0, 0.0));
            set_object_held(app.world_mut(), thing, true);
            assert!(!is_object_held(app.world(), thing), "only while playing");
            app.world_mut().resource_mut::<NextState<EngineMode>>().set(EngineMode::Playing);
            run(&mut app, 2.5);
            assert!((place(&app, thing).y - 0.5).abs() < 0.05, "{}", place(&app, thing));
        }
    }
}
