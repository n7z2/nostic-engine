//! Solid things hitting each other while playing: the classes' `on_hit`
//! (Unreal's `AActor::NotifyHit` / `UPrimitiveComponent::OnComponentHit`,
//! Unity's `OnCollisionEnter`), from the contacts physics hears
//! ([`SolidHit`]: objects that simulate physics hitting anything, and
//! characters' movement running into things).
//!
//! - Once per contact, as two things start touching, not every frame they
//!   touch; both objects' classes are told, each with the other.
//! - Each is told with a [`super::Hit`] on the other (Unreal's `FHitResult`): the other
//!   object, where they touched, the way the other pushed this one (so the two
//!   are told opposite normals), the other's tags and what the other's part that
//!   was touched is made of (its physics material and surface type; a
//!   character's capsule is made of none). `impulse` (newton-seconds) is the same
//!   for both, 0 when a character's own walking was stopped (it's moved, not
//!   pushed).
//! - The level's walls and floors are hit too (`other` is their object), but
//!   two of them never hit each other: they don't move.
//! - Each part (mesh) of a model is hit on its own, as Unity's colliders: a
//!   wall of the floor's own model is a new hit. Not a part slid onto while
//!   touching another of the same object (a floor's seam), nor parts meeting a
//!   step or two apart in one landing; any that still arrive in one frame are
//!   one hit, the hardest contact's, never their sum (each estimates the whole
//!   collision). Another face of the same mesh while still touching isn't a
//!   new hit.
//! - Every object with a class hears its hits unless its hit events are off
//!   (Properties > Collision, `physics.set_hit_events`; Unreal's Simulation
//!   Generates Hit Events); the other is still told. Only what blocks each
//!   other hits ([`crate::collision`]).

use bevy::{
    ecs::{entity_disabling::Disabled, event::EventCursor},
    prelude::*,
};

use super::{
    call_actor,
    looking::{hit_on, root_of},
    Call, PlaySet,
};
use crate::{collision::resolved_of, physics::SolidHit};

pub(super) fn build(app: &mut App) {
    app.add_systems(Update, tell_hits.in_set(PlaySet::Hits));
}

/// One hit between two objects this frame, to be told to both.
struct ObjectHit {
    objects: (Entity, Entity),
    /// The colliders of the two that touched (those of the hardest contact).
    colliders: (Entity, Entity),
    point: Vec3,
    /// The way the second pushed the first.
    normal: Vec3,
    /// The hardest contact's: each is already the whole collision's (the
    /// body's full mass met the other), so they aren't added up.
    impulse: f32,
}

/// Tells the classes this frame's hits. Contacts between parts of the same two
/// objects (a crate landing across two meshes of one floor model) are one hit:
/// the hardest contact's, as each already stands for the whole collision.
fn tell_hits(world: &mut World, mut cursor: Local<EventCursor<SolidHit>>) {
    let Some(events) = world.get_resource::<Events<SolidHit>>() else { return };
    let solid_hits: Vec<SolidHit> = cursor.read(events).copied().collect();
    let gone = |world: &World, e: Entity| world.get_entity(e).map_or(true, |e| e.contains::<Disabled>());
    let mut hits: Vec<ObjectHit> = Vec::new();
    for hit in solid_hits {
        if gone(world, hit.first) || gone(world, hit.second) {
            continue;
        }
        let (a, b) = (root_of(world, hit.first), root_of(world, hit.second));
        if a == b {
            continue;
        }
        match hits.iter_mut().find(|h| h.objects == (a, b) || h.objects == (b, a)) {
            Some(same) => {
                let (normal, colliders) =
                    if same.objects == (a, b) { (hit.normal, (hit.first, hit.second)) } else { (-hit.normal, (hit.second, hit.first)) };
                if hit.impulse > same.impulse {
                    (same.colliders, same.point, same.normal, same.impulse) = (colliders, hit.point, normal, hit.impulse);
                }
            }
            None => hits.push(ObjectHit {
                objects: (a, b),
                colliders: (hit.first, hit.second),
                point: hit.point,
                normal: hit.normal,
                impulse: hit.impulse,
            }),
        }
    }
    for hit in hits {
        let ObjectHit { objects: (a, b), colliders: (on_a, on_b), point, normal, impulse } = hit;
        // Each told only while both are still there: an `on_hit` may remove one.
        for (me, other, others_collider, normal) in [(a, b, on_b, normal), (b, a, on_a, -normal)] {
            if !gone(world, me) && !gone(world, other) && resolved_of(world, me).hit_events {
                let hit = hit_on(world, others_collider, point, normal, 0.0);
                call_actor(world, me, Call::Hit { other, hit: &hit, impulse });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use serde::{Deserialize, Serialize};

    use super::*;
    use crate::{
        actor::{Actor, ActorAppExt, ActorContext, ActorData, ClassFields, Hit},
        character::Pawn,
        level::{spawn_object, LevelObjectData, ObjectKind, Shape},
        physics::PhysicsProp,
        testing::{floor, run, solid, test_app_with},
    };

    /// One `on_hit`, as the class was told it.
    #[derive(Clone, Copy, Debug)]
    struct Told {
        other: Entity,
        point: Vec3,
        normal: Vec3,
        impulse: f32,
        /// The hit's own object and distance.
        on: (Entity, f32),
    }

    /// Writes down its hits; with `remove_other`, removes what hit it.
    #[derive(Component, Default, Serialize, Deserialize, ClassFields)]
    #[serde(default)]
    struct Recorder {
        remove_other: bool,
        #[serde(skip)]
        told: Vec<Told>,
        /// Each hit's tags, physics material and surface type.
        #[serde(skip)]
        made_of: Vec<(Vec<String>, String, String)>,
    }

    impl Actor for Recorder {
        const TICKS: bool = false;
        fn on_hit(&mut self, ctx: &mut ActorContext, other: Entity, hit: &Hit, impulse: f32) {
            self.told.push(Told { other, point: hit.point, normal: hit.normal, impulse, on: (hit.object, hit.distance) });
            self.made_of.push((hit.tags.clone(), hit.physics_material.clone(), hit.surface.clone()));
            if self.remove_other {
                ctx.world().despawn(other);
            }
        }
    }

    fn app() -> App {
        test_app_with(60.0, |app: &mut App| {
            app.add_actor::<Recorder>();
        })
    }

    fn recorded(data: LevelObjectData) -> LevelObjectData {
        data.with_actor(ActorData::new("Recorder"))
    }

    /// A 10 kg ball of 0.25 m at `at`, starting at `speed`, weightless or not.
    fn ball(at: Vec3, speed: Vec3, gravity: f32) -> LevelObjectData {
        let mut ball = solid(Shape::Sphere { radius: 0.25 }, Transform::from_translation(at));
        ball.name = "Ball".into();
        let physics = PhysicsProp { mass: 10.0, gravity, start_speed: speed.into(), ..default() };
        ball.physics = Some(physics);
        recorded(ball)
    }

    fn told(app: &App, of: Entity) -> Vec<Told> {
        app.world().get::<Recorder>(of).map(|r| r.told.clone()).unwrap_or_default()
    }

    #[test]
    fn a_falling_ball_and_the_floor_are_told_once_how_hard_they_hit() {
        let mut app = app();
        let floor = spawn_object(app.world_mut(), &recorded(floor()));
        // From 1.25 m (its bottom at 1 m above the floor): it lands at 4.43 m/s.
        let ball = spawn_object(app.world_mut(), &ball(Vec3::new(0.0, 1.25, 0.0), Vec3::ZERO, 1.0));
        run(&mut app, 2.0);

        let [on_ball] = told(&app, ball)[..] else { panic!("{:?}", told(&app, ball)) };
        assert_eq!(on_ball.other, floor);
        assert!(on_ball.normal.abs_diff_eq(Vec3::Y, 1e-3), "pushed up: {}", on_ball.normal);
        assert!(on_ball.point.y.abs() < 0.05 && on_ball.point.xz().length() < 0.05, "under it: {}", on_ball.point);
        let momentum = 10.0 * (2.0f32 * 9.81 * 1.0).sqrt();
        assert!((on_ball.impulse - momentum).abs() < momentum * 0.15, "about m v = {momentum}: {}", on_ball.impulse);

        let [on_floor] = told(&app, floor)[..] else { panic!("{:?}", told(&app, floor)) };
        assert_eq!(on_floor.other, ball);
        assert_eq!((on_floor.point, on_floor.normal, on_floor.impulse), (on_ball.point, -on_ball.normal, on_ball.impulse));
    }

    /// With its hit events off a ball isn't told it landed; the floor still is.
    /// One whose filter ignores physics objects is fallen through: no hit at all.
    #[test]
    fn hit_events_off_or_a_filter_that_ignores_it_tells_no_hit() {
        use crate::collision::{CollisionFilter, CollisionResponse, ObjectCollision, PHYSICS_OBJECT, STATIC};
        let mut app = app();
        let floor = spawn_object(app.world_mut(), &recorded(floor()));
        let quiet = ObjectCollision { hit_events: false, ..default() };
        let quiet_ball = spawn_object(app.world_mut(), &LevelObjectData { collision: quiet, ..ball(Vec3::new(0.0, 1.25, 0.0), Vec3::ZERO, 1.0) });
        let ghost_shelf = ObjectCollision {
            filter: CollisionFilter::CUSTOM.into(),
            custom: Some(CollisionFilter::new("", STATIC).with(PHYSICS_OBJECT, CollisionResponse::Ignore)),
            ..default()
        };
        let shelf = solid(Shape::Cuboid { size: [1.0, 0.1, 1.0] }, Transform::from_xyz(3.0, 1.0, 0.0));
        let shelf = spawn_object(app.world_mut(), &recorded(LevelObjectData { collision: ghost_shelf, ..shelf }));
        let through = spawn_object(app.world_mut(), &ball(Vec3::new(3.0, 2.0, 0.0), Vec3::ZERO, 1.0));
        run(&mut app, 2.0);
        assert!(told(&app, quiet_ball).is_empty(), "{:?}", told(&app, quiet_ball));
        let others: Vec<Entity> = told(&app, floor).iter().map(|t| t.other).collect();
        assert_eq!(others, [quiet_ball, through], "the floor is told both; the second fell through the shelf");
        assert!(told(&app, shelf).is_empty());
        assert!(app.world().get::<Transform>(through).unwrap().translation.y < 0.5);
    }

    #[test]
    fn a_thrown_ball_hits_a_wall_with_its_momentum_and_a_bouncy_one_twice_as_hard() {
        let mut app = app();
        let wall = solid(Shape::Cuboid { size: [0.2, 3.0, 3.0] }, Transform::from_xyz(3.0, 1.5, 0.0));
        let wall = spawn_object(app.world_mut(), &wall);
        // Weightless, at 4 m/s toward the wall; another bounces off it.
        let ball = spawn_object(app.world_mut(), &ball(Vec3::new(0.0, 1.5, 0.0), Vec3::new(4.0, 0.0, 0.0), 0.0));
        let mut bouncy = self::ball(Vec3::new(0.0, 1.5, 1.0), Vec3::new(4.0, 0.0, 0.0), 0.0);
        bouncy.physics.as_mut().unwrap().bounciness = 1.0;
        let bouncy = spawn_object(app.world_mut(), &bouncy);
        run(&mut app, 2.0);

        let [hit] = told(&app, ball)[..] else { panic!("{:?}", told(&app, ball)) };
        assert_eq!(hit.other, wall, "the level's walls are hit too");
        assert!(hit.normal.abs_diff_eq(Vec3::NEG_X, 1e-3), "{}", hit.normal);
        assert!((hit.point.x - 2.9).abs() < 0.05, "on the wall's face: {}", hit.point);
        assert!((hit.impulse - 40.0).abs() < 4.0, "10 kg stopped from 4 m/s: {}", hit.impulse);

        // Bounced straight back: once, twice the push (stopped and sent back).
        let [hit] = told(&app, bouncy)[..] else { panic!("{:?}", told(&app, bouncy)) };
        assert!((hit.impulse - 80.0).abs() < 8.0, "{}", hit.impulse);
    }

    #[test]
    fn a_bouncing_ball_hits_the_floor_at_each_bounce_more_softly() {
        let mut app = app();
        let floor = spawn_object(app.world_mut(), &floor());
        let mut bouncy = ball(Vec3::new(0.0, 2.25, 0.0), Vec3::ZERO, 1.0);
        bouncy.physics.as_mut().unwrap().bounciness = 0.5;
        let bouncy = spawn_object(app.world_mut(), &bouncy);
        run(&mut app, 4.0);
        let hits = told(&app, bouncy);
        assert!(hits.len() >= 2, "{hits:?}");
        assert!(hits.iter().all(|t| t.other == floor && t.normal.abs_diff_eq(Vec3::Y, 1e-3)), "{hits:?}");
        // From 2 m: 6.26 m/s, stopped and sent back at half: about 94 N s.
        assert!((hits[0].impulse - 94.0).abs() < 94.0 * 0.15, "{hits:?}");
        assert!(hits[1].impulse < hits[0].impulse * 0.7, "softer: {hits:?}");
    }

    #[test]
    fn a_floor_of_two_meshes_is_hit_once_not_twice_as_hard() {
        let mut app = app();
        // One object whose two meshes meet under the ball, at x = 0.
        let half = solid(Shape::Plane { size: [2.0; 2], subdivisions: 0 }, Transform::from_xyz(-1.0, 0.0, 0.0));
        let floor = spawn_object(app.world_mut(), &half);
        let mesh = app.world_mut().resource_mut::<Assets<Mesh>>().add(Plane3d::default().mesh().size(2.0, 2.0));
        app.world_mut().spawn((Mesh3d(mesh), Transform::from_xyz(2.0, 0.0, 0.0), ChildOf(floor)));
        let ball = spawn_object(app.world_mut(), &ball(Vec3::new(0.0, 1.25, 0.0), Vec3::ZERO, 1.0));
        run(&mut app, 2.0);
        let colliders = app.world_mut().query::<&crate::physics::WorldCollider>().iter(app.world()).count();
        assert_eq!(colliders, 2, "a collider for each mesh");
        let [hit] = told(&app, ball)[..] else { panic!("{:?}", told(&app, ball)) };
        assert_eq!(hit.other, floor);
        let momentum = 10.0 * (2.0f32 * 9.81 * 1.0).sqrt();
        assert!((hit.impulse - momentum).abs() < momentum * 0.15, "about m v = {momentum}: {}", hit.impulse);
    }

    #[test]
    fn a_wall_of_the_floors_own_model_is_a_new_hit() {
        let mut app = app();
        // One object: a floor, and a wall mesh standing on it at x = 3.
        let floor = solid(Shape::Plane { size: [10.0; 2], subdivisions: 0 }, Transform::IDENTITY);
        let floor = spawn_object(app.world_mut(), &floor);
        let mesh = app.world_mut().resource_mut::<Assets<Mesh>>().add(Cuboid::new(0.2, 2.0, 4.0).mesh());
        app.world_mut().spawn((Mesh3d(mesh), Transform::from_xyz(3.0, 1.0, 0.0), ChildOf(floor)));
        // Landing just above the floor and sliding (no friction) at 4 m/s into the wall.
        let mut slider = ball(Vec3::new(0.0, 0.3, 0.0), Vec3::new(4.0, 0.0, 0.0), 1.0);
        slider.physics.as_mut().unwrap().friction = 0.0;
        let slider = spawn_object(app.world_mut(), &slider);
        run(&mut app, 2.0);
        let hits = told(&app, slider);
        let [landed, walled] = hits[..] else { panic!("{hits:?}") };
        assert!(landed.other == floor && landed.normal.abs_diff_eq(Vec3::Y, 1e-3), "{landed:?}");
        assert!(walled.other == floor && walled.normal.abs_diff_eq(Vec3::NEG_X, 1e-3), "{walled:?}");
        assert!((walled.impulse - 40.0).abs() < 6.0, "10 kg stopped from 4 m/s: {walled:?}");
    }

    #[test]
    fn a_character_walking_into_a_wall_hits_it_once_and_props_hit_characters() {
        let mut app = app();
        spawn_object(app.world_mut(), &floor());
        let wall = solid(Shape::Cuboid { size: [3.0, 3.0, 0.2] }, Transform::from_xyz(0.0, 1.5, -2.0));
        let wall = spawn_object(app.world_mut(), &recorded(wall));
        let player = LevelObjectData::new("Player", Transform::IDENTITY, ObjectKind::Player);
        let player = spawn_object(app.world_mut(), &recorded(player));
        run(&mut app, 0.5);
        let landed = told(&app, player);
        assert!(landed.iter().all(|t| t.other != wall), "{landed:?}");

        // Forward (-Z) for two seconds, a second of it against the wall.
        for _ in 0..120 {
            app.world_mut().get_mut::<Pawn>(player).unwrap().movement = Vec3::NEG_Z;
            app.update();
        }
        let on_player: Vec<Told> = told(&app, player).into_iter().filter(|t| t.other == wall).collect();
        let [hit] = on_player[..] else { panic!("once: {on_player:?}") };
        assert!(hit.normal.abs_diff_eq(Vec3::Z, 1e-3) && hit.impulse == 0.0, "{hit:?}");
        let [on_wall] = told(&app, wall)[..] else { panic!("{:?}", told(&app, wall)) };
        assert_eq!((on_wall.other, on_wall.point, on_wall.impulse), (player, hit.point, 0.0));
        assert!(on_wall.normal.abs_diff_eq(Vec3::NEG_Z, 1e-3), "{}", on_wall.normal);

        // A ball thrown at it: both told, with how hard (it can't push a character).
        let at = app.world().get::<Transform>(player).unwrap().translation;
        let ball = spawn_object(app.world_mut(), &ball(at + Vec3::new(3.0, 1.0, 0.0), Vec3::new(-5.0, 0.0, 0.0), 0.0));
        run(&mut app, 1.5);
        let from_ball: Vec<Told> = told(&app, player).into_iter().filter(|t| t.other == ball).collect();
        let [hit] = from_ball[..] else { panic!("once: {from_ball:?}") };
        assert!(hit.impulse > 40.0 && hit.normal.x < -0.9, "{hit:?}");
        let [on_ball] = told(&app, ball)[..] else { panic!("{:?}", told(&app, ball)) };
        assert_eq!(on_ball.other, player);
    }

    #[test]
    fn an_object_removed_by_a_hit_is_told_no_more() {
        let mut app = app();
        // Each removes what hits it: whichever is told first, the other isn't.
        let removing = |mut data: LevelObjectData| {
            data.actor.as_mut().unwrap().fields.insert("remove_other".into(), ron::Value::Bool(true));
            data
        };
        let floor = spawn_object(app.world_mut(), &removing(recorded(floor())));
        let ball = spawn_object(app.world_mut(), &removing(ball(Vec3::new(0.0, 1.0, 0.0), Vec3::ZERO, 1.0)));
        run(&mut app, 1.5);
        assert_eq!(told(&app, floor).len() + told(&app, ball).len(), 1);
    }

    fn made_of(app: &App, of: Entity) -> Vec<(Vec<String>, String, String)> {
        app.world().get::<Recorder>(of).map(|r| r.made_of.clone()).unwrap_or_default()
    }

    /// Each is told the hit on the other: that object, no distance, its tags and what the
    /// part of it that was touched is made of. A ball of rubber landing on a floor of wood
    /// is told Wood and the floor Rubber; a player walking into a wall of none is told
    /// Default, and the wall the player's capsule, of none too.
    #[test]
    fn a_hit_tells_what_the_other_is_made_of() {
        use crate::{actor::DataAssets, physics::material::{given, DEFAULT_SURFACE}};
        let mut app = app();
        let (wood, rubber) = ("Physics/Wood.physmat.ron", "Physics/Rubber.physmat.ron");
        app.world_mut().resource_mut::<DataAssets>().read_instead(given(&[(wood, "(surface: \"Wood\")"), (rubber, "(friction: 1.0, surface: \"Rubber\")")]));
        let mut ground = recorded(floor());
        ground.collision.physics_material = wood.into();
        ground.tags = vec!["Ground".into()];
        let ground = spawn_object(app.world_mut(), &ground);
        let mut rubber_ball = ball(Vec3::new(0.0, 1.25, 0.0), Vec3::ZERO, 1.0);
        rubber_ball.collision.physics_material = rubber.into();
        let rubber_ball = spawn_object(app.world_mut(), &rubber_ball);
        run(&mut app, 2.0);
        let [on_ball] = told(&app, rubber_ball)[..] else { panic!("{:?}", told(&app, rubber_ball)) };
        assert_eq!(on_ball.on, (ground, 0.0), "the hit is on the other, no distance");
        assert_eq!(made_of(&app, rubber_ball), [(vec!["Ground".to_owned()], wood.to_owned(), "Wood".to_owned())]);
        let [on_floor] = told(&app, ground)[..] else { panic!("{:?}", told(&app, ground)) };
        assert_eq!(on_floor.on, (rubber_ball, 0.0));
        assert_eq!(made_of(&app, ground), [(vec![], rubber.to_owned(), "Rubber".to_owned())]);

        let wall = solid(Shape::Cuboid { size: [3.0, 3.0, 0.2] }, Transform::from_xyz(5.0, 1.5, -2.0));
        let wall = spawn_object(app.world_mut(), &recorded(wall));
        let player = LevelObjectData::new("Player", Transform::from_xyz(5.0, 0.0, 0.0), ObjectKind::Player);
        let player = spawn_object(app.world_mut(), &recorded(player));
        run(&mut app, 0.5);
        for _ in 0..120 {
            app.world_mut().get_mut::<Pawn>(player).unwrap().movement = Vec3::NEG_Z;
            app.update();
        }
        let walled = told(&app, player).iter().position(|t| t.other == wall).expect("it walked into the wall");
        assert_eq!(made_of(&app, player)[walled], (vec![], String::new(), DEFAULT_SURFACE.to_owned()));
        let landed = told(&app, player).iter().position(|t| t.other == ground).expect("it stood on the floor");
        assert_eq!(made_of(&app, player)[landed].2, "Wood", "the floor it landed on");
        let [on_wall] = told(&app, wall)[..] else { panic!("{:?}", told(&app, wall)) };
        assert_eq!(on_wall.on.0, player);
        assert_eq!(made_of(&app, wall), [(vec![], String::new(), DEFAULT_SURFACE.to_owned())], "a character's capsule is of none");
    }
}
