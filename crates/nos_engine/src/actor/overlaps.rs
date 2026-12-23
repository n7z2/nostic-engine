//! What is in each collision volume while playing, and the events that say so:
//! `on_overlap_begin` / `on_overlap_end` (Unreal's `NotifyActorBeginOverlap` /
//! `NotifyActorEndOverlap`), `physics.overlapping` (`GetOverlappingActors`) and
//! volumes set from code. The volumes themselves are in [`crate::volume`].
//! An object's own volume and those of its components ([`crate::level::components`])
//! all tell its class: something comes in when it's in the first of them, and goes
//! out when it's in none, as Unreal's actor overlaps. Guide:
//! `docs/manual/ActorContext.md`, "physics".

use avian3d::prelude::{SpatialQueryFilter, SpatialQueryPipeline};
use bevy::{ecs::entity_disabling::Disabled, prelude::*};

use super::{
    call_actor,
    group::PhysicsGroup,
    looking::{root_of, world_transform},
    ActorData, BeforePlay, Begun, Call, PlaySet, StopSet,
};
use crate::{
    collision::{resolved_of, CollisionChannels, CollisionFilter, CollisionResponse, ResolvedCollision},
    level::{components::component_entities, tag_matches, ObjectComponent, Tags},
    physics::CollisionReady,
    volume::CollisionVolume,
    EngineMode,
};

pub(super) fn build(app: &mut App) {
    app.add_systems(Update, update_overlaps.in_set(PlaySet::Overlaps))
        .add_systems(OnExit(EngineMode::Playing), forget_overlaps.in_set(StopSet::Cleanup));
}

/// What is in a volume (an object's, or one of its components'), in the order it
/// came in.
#[derive(Component, Clone, Debug, Default)]
struct Overlaps(Vec<Entity>);

/// The volume was set by game code; gone when play stops (level objects get
/// their own back from the level).
#[derive(Component)]
struct VolumeSetInPlay;

/// The objects in a volume now: those whose colliders are in it, but not its
/// own object or removed ones; that its `filter` and theirs don't ignore
/// ([`ResolvedCollision::with`]: a Block counts, as a volume blocks nothing);
/// that set off volumes (overlap events: Static ones, the level's walls and
/// floors, don't unless set to, as Unreal's static meshes); and with its
/// `only_tag`.
fn inside(world: &World, (at, owner): (Entity, Entity), volume: &CollisionVolume, filter: &ResolvedCollision) -> Vec<Entity> {
    let Some(pipeline) = world.get_resource::<SpatialQueryPipeline>() else { return Vec::new() };
    let placed = volume.placed(&world_transform(world, at));
    let query = SpatialQueryFilter::default();
    let mut found: Vec<Entity> = Vec::new();
    for collider in pipeline.shape_intersections(&placed.collider(), placed.center, placed.rotation, &query) {
        let object = root_of(world, collider);
        if object == owner || found.contains(&object) || world.get::<Disabled>(object).is_some() {
            continue;
        }
        let theirs = resolved_of(world, object);
        if !theirs.overlap_events || filter.with(&theirs) == CollisionResponse::Ignore {
            continue;
        }
        let tagged = |tags: &Tags| tags.0.iter().any(|tag| tag_matches(tag, &volume.only_tag));
        if !volume.only_tag.is_empty() && !world.get::<Tags>(object).is_some_and(tagged) {
            continue;
        }
        found.push(object);
    }
    found
}

/// The collision filter a volume names, in layers, as `channels` worked it out
/// once; Overlap All Movable for a name there's none of, said in the log once
/// per name (`unknown`).
fn filter_of(channels: &CollisionChannels, volume: &CollisionVolume, unknown: &mut Vec<String>) -> ResolvedCollision {
    let named = |name: &str| channels.filter(name).map(|(_, resolved)| *resolved);
    named(&volume.filter).unwrap_or_else(|| {
        let name = volume.filter.trim();
        if !unknown.iter().any(|known| known == name) {
            warn!("No collision filter called \"{name}\" (Project Settings > Collision): its volumes overlap all movable things");
            unknown.push(name.to_owned());
        }
        named(CollisionFilter::OVERLAP_ALL_MOVABLE).expect("built in")
    })
}

/// The object a volume is of: its own, or the one it's a component of.
fn owner_of(world: &World, volume: Entity) -> Entity {
    if world.get::<ObjectComponent>(volume).is_some() {
        root_of(world, volume)
    } else {
        volume
    }
}

/// The volumes of `owner`: its own and its components', those that have one.
fn volumes_of(world: &World, owner: Entity) -> Vec<Entity> {
    let mut all = vec![owner];
    all.extend(component_entities(world, owner));
    all.retain(|e| world.get::<CollisionVolume>(*e).is_some());
    all
}

/// Whether `other` is in a volume of `owner` other than `but`, as the volumes last said.
fn in_another(world: &World, owner: Entity, but: Entity, other: Entity) -> bool {
    let mut all = vec![owner];
    all.extend(component_entities(world, owner));
    all.into_iter().filter(|e| *e != but).any(|e| world.get::<Overlaps>(e).is_some_and(|o| o.0.contains(&other)))
}

/// Works out what is in every volume and tells the classes what came in and
/// went out (of all of an object's volumes: [`in_another`]). Once the level can
/// be collided with, and for a class only after its `on_begin`.
fn update_overlaps(
    world: &mut World,
    mut unknown_filters: Local<Vec<String>>,
    taken_away: &mut QueryState<(Entity, &Overlaps), Without<CollisionVolume>>,
    removed: &mut QueryState<Entity, (With<Overlaps>, With<Disabled>)>,
    volumes: &mut QueryState<(Entity, &CollisionVolume)>,
) {
    // A volume taken away: everything in it leaves (unless it's in another of the object's).
    let gone: Vec<(Entity, Vec<Entity>)> = taken_away.iter(world).map(|(e, o)| (e, o.0.clone())).collect();
    for (e, left) in gone {
        world.entity_mut(e).remove::<Overlaps>();
        let owner = owner_of(world, e);
        for other in left {
            if !in_another(world, owner, e, other) {
                call_actor(world, owner, Call::OverlapEnd(other));
            }
        }
    }
    // Its object removed: nothing more to tell it.
    let removed: Vec<Entity> = removed.iter(world).collect();
    for e in removed {
        world.entity_mut(e).remove::<Overlaps>();
    }
    if !world.resource::<CollisionReady>().is_ready() {
        return;
    }
    let volumes: Vec<(Entity, CollisionVolume)> = volumes.iter(world).map(|(e, v)| (e, v.clone())).collect();
    for (e, volume) in volumes {
        let owner = owner_of(world, e);
        let (Ok(entity), Ok(object)) = (world.get_entity(e), world.get_entity(owner)) else { continue };
        // Removed by an earlier event this frame, or its class hasn't begun.
        if entity.contains::<Disabled>() || object.contains::<Disabled>() || (object.contains::<ActorData>() && !object.contains::<Begun>()) {
            continue;
        }
        let filter = match world.get_resource::<CollisionChannels>() {
            Some(channels) => filter_of(channels, &volume, &mut unknown_filters),
            None => filter_of(&CollisionChannels::default(), &volume, &mut unknown_filters),
        };
        let now = inside(world, (e, owner), &volume, &filter);
        let before = world.get::<Overlaps>(e).map(|o| o.0.clone()).unwrap_or_default();
        let left: Vec<Entity> = before.iter().copied().filter(|o| !now.contains(o)).collect();
        let came: Vec<Entity> = now.iter().copied().filter(|o| !before.contains(o)).collect();
        if left.is_empty() && came.is_empty() && world.get::<Overlaps>(e).is_some() {
            continue;
        }
        world.entity_mut(e).insert(Overlaps(before));
        // One at a time, as Unreal: each is in the list (or out of it) by its
        // event. Until an event takes the volume or its object away.
        for other in left {
            if !active(world, e, owner) {
                break;
            }
            if let Some(mut overlaps) = world.get_mut::<Overlaps>(e) {
                overlaps.0.retain(|x| *x != other);
            }
            if !in_another(world, owner, e, other) {
                call_actor(world, owner, Call::OverlapEnd(other));
            }
        }
        for other in came {
            if !active(world, e, owner) {
                break;
            }
            // Removed by an earlier event this frame: it never came in.
            if world.get_entity(other).map_or(true, |o| o.contains::<Disabled>()) {
                continue;
            }
            let already = in_another(world, owner, e, other);
            if let Some(mut overlaps) = world.get_mut::<Overlaps>(e) {
                overlaps.0.push(other);
            }
            if !already {
                call_actor(world, owner, Call::OverlapBegin(other));
            }
        }
    }
}

/// It's there and still has its volume, and its object is there.
fn active(world: &World, e: Entity, owner: Entity) -> bool {
    let there = |e: Entity| world.get_entity(e).is_ok_and(|e| !e.contains::<Disabled>());
    there(owner) && there(e) && world.get::<CollisionVolume>(e).is_some()
}

/// On Stop: nothing is in any volume, and volumes set by code go.
fn forget_overlaps(
    mut commands: Commands,
    // Removed objects are back by now (`StopSet::Revive`).
    overlaps: Query<Entity, With<Overlaps>>,
    set_in_play: Query<(Entity, Has<BeforePlay>), With<VolumeSetInPlay>>,
) {
    for e in &overlaps {
        commands.entity(e).remove::<Overlaps>();
    }
    for (e, level_object) in &set_in_play {
        // A level object's own comes back with the rest of it (`restore_level`).
        if level_object {
            commands.entity(e).remove::<VolumeSetInPlay>();
        } else {
            commands.entity(e).remove::<(VolumeSetInPlay, CollisionVolume)>();
        }
    }
}

impl PhysicsGroup<'_, '_> {
    /// Gives an object a collision volume, or changes the one it has, until play
    /// stops: a box, sphere or capsule that blocks nothing and tells its class
    /// what comes in and goes out (`on_overlap_begin` / `on_overlap_end`) from
    /// the next frame. One per object; it moves, turns and sizes with it.
    /// Unreal: adding a `UBoxComponent` (`USphereComponent`, `UCapsuleComponent`)
    /// with `SetBoxExtent` and a collision preset.
    pub fn set_volume(self, of: Entity, volume: CollisionVolume) {
        let Ok(mut object) = self.ctx.ecs.get_entity_mut(of) else { return };
        if object.get::<CollisionVolume>() != Some(&volume) {
            object.insert(volume);
        }
        object.insert(VolumeSetInPlay);
    }

    /// Takes an object's volume away until play stops: what was in it gets
    /// `on_overlap_end` next frame. Unreal: `UActorComponent::DestroyComponent`.
    pub fn remove_volume(self, of: Entity) {
        if let Ok(mut object) = self.ctx.ecs.get_entity_mut(of) {
            object.remove::<CollisionVolume>();
        }
    }

    /// What is in this actor's volumes (its own and its components'), in the
    /// order it came in: the same objects `on_overlap_begin` told it about and
    /// `on_overlap_end` not yet. Empty without a volume. Unreal:
    /// `AActor::GetOverlappingActors`.
    pub fn overlapping(self) -> Vec<Entity> {
        let me = self.ctx.entity;
        self.overlapping_of(me)
    }

    /// What is in another object's volume. Unreal: `GetOverlappingActors` on
    /// that actor.
    pub fn overlapping_of(self, of: Entity) -> Vec<Entity> {
        let world = &*self.ctx.ecs;
        let Ok(object) = world.get_entity(of) else { return Vec::new() };
        if object.contains::<Disabled>() {
            return Vec::new();
        }
        let there = |e: &Entity| world.get_entity(*e).is_ok_and(|e| !e.contains::<Disabled>());
        let mut all: Vec<Entity> = Vec::new();
        for volume in volumes_of(world, of) {
            for other in world.get::<Overlaps>(volume).map(|o| o.0.as_slice()).unwrap_or_default() {
                if there(other) && !all.contains(other) {
                    all.push(*other);
                }
            }
        }
        all
    }

    /// `other` is in this actor's volume. Unreal: `AActor::IsOverlappingActor`.
    pub fn is_overlapping(self, other: Entity) -> bool {
        self.overlapping().contains(&other)
    }
}

#[cfg(test)]
mod tests {
    use serde::{Deserialize, Serialize};

    use super::*;
    use crate::{
        actor::{Actor, ActorAppExt, ActorContext, ClassFields},
        level::{spawn_object, LevelObjectData, ObjectKind, Shape},
        testing::{floor, run, solid, stop, test_app_with},
    };

    /// Writes down what its volume tells it: "+Crate", "-Crate".
    #[derive(Component, Default, Serialize, Deserialize, ClassFields)]
    #[serde(default)]
    struct Gate {
        #[serde(skip)]
        seen: Vec<String>,
    }

    impl Actor for Gate {
        const TICKS: bool = false;
        fn on_overlap_begin(&mut self, ctx: &mut ActorContext, other: Entity) {
            self.seen.push(format!("+{}", ctx.get::<Name>(other).map_or("?", |n| n.as_str())));
        }
        fn on_overlap_end(&mut self, ctx: &mut ActorContext, other: Entity) {
            self.seen.push(format!("-{}", ctx.get::<Name>(other).map_or("?", |n| n.as_str())));
        }
    }

    fn crate_at(name: &str, at: Vec3) -> LevelObjectData {
        let mut data = solid(Shape::Cuboid { size: [0.5; 3] }, Transform::from_translation(at));
        data.name = name.into();
        data
    }

    fn only_characters(volume: CollisionVolume) -> CollisionVolume {
        CollisionVolume { filter: CollisionFilter::OVERLAP_CHARACTERS.into(), ..volume }
    }

    fn gate(name: &str, at: Vec3, volume: CollisionVolume) -> LevelObjectData {
        LevelObjectData::new(name, Transform::from_translation(at), ObjectKind::Empty)
            .with_actor(crate::actor::ActorData::new("Gate"))
            .with_volume(volume)
    }

    fn seen(app: &App, gate: Entity) -> Vec<String> {
        app.world().get::<Gate>(gate).map(|g| g.seen.clone()).unwrap_or_default()
    }

    fn ctx(app: &mut App, me: Entity) -> ActorContext<'_> {
        ActorContext { ecs: app.world_mut(), entity: me }
    }

    fn put(app: &mut App, e: Entity, at: Vec3) {
        app.world_mut().get_mut::<Transform>(e).unwrap().translation = at;
    }

    #[test]
    fn volumes_tell_their_class_what_comes_and_goes() {
        let mut app = test_app_with(60.0, |app: &mut App| {
            app.add_actor::<Gate>();
        });
        spawn_object(app.world_mut(), &floor());
        let gate = spawn_object(app.world_mut(), &gate("Gate", Vec3::new(0.0, 1.5, 0.0), CollisionVolume::cuboid(Vec3::ONE)));
        let crate_ = spawn_object(app.world_mut(), &crate_at("Crate", Vec3::new(5.0, 1.5, 0.0)));
        run(&mut app, 0.5);
        assert!(seen(&app, gate).is_empty(), "the floor is under it, the crate away: {:?}", seen(&app, gate));

        put(&mut app, crate_, Vec3::new(0.5, 1.5, 0.0));
        run(&mut app, 0.2);
        assert_eq!(seen(&app, gate), ["+Crate"]);
        assert_eq!(ctx(&mut app, gate).physics().overlapping(), [crate_]);
        assert!(ctx(&mut app, gate).physics().is_overlapping(crate_));
        run(&mut app, 0.2);
        assert_eq!(seen(&app, gate), ["+Crate"], "told once");

        put(&mut app, crate_, Vec3::new(5.0, 1.5, 0.0));
        run(&mut app, 0.2);
        assert_eq!(seen(&app, gate), ["+Crate", "-Crate"]);
        assert!(ctx(&mut app, gate).physics().overlapping().is_empty());

        // Removed while in it: it leaves.
        put(&mut app, crate_, Vec3::new(0.0, 1.5, 0.0));
        run(&mut app, 0.2);
        ctx(&mut app, gate).world().despawn(crate_);
        run(&mut app, 0.2);
        assert_eq!(seen(&app, gate), ["+Crate", "-Crate", "+Crate", "-Crate"]);
        assert!(ctx(&mut app, gate).physics().overlapping().is_empty());
    }

    /// Removes every object tagged "Prey" but the first that comes in.
    #[derive(Component, Default, Serialize, Deserialize, ClassFields)]
    #[serde(default)]
    struct Hunter {
        #[serde(skip)]
        seen: Vec<String>,
    }

    impl Actor for Hunter {
        const TICKS: bool = false;
        fn on_overlap_begin(&mut self, ctx: &mut ActorContext, other: Entity) {
            self.seen.push(format!("+{}", ctx.get::<Name>(other).map_or("?", |n| n.as_str())));
            for prey in ctx.world().all_with_tag("Prey") {
                if prey != other {
                    ctx.world().despawn(prey);
                }
            }
        }
        fn on_overlap_end(&mut self, ctx: &mut ActorContext, other: Entity) {
            self.seen.push(format!("-{}", ctx.get::<Name>(other).map_or("?", |n| n.as_str())));
        }
    }

    #[test]
    fn objects_removed_by_an_earlier_event_never_come_in() {
        let mut app = test_app_with(60.0, |app: &mut App| {
            app.add_actor::<Hunter>();
        });
        spawn_object(app.world_mut(), &floor());
        let hunter = LevelObjectData::new("Hunter", Transform::from_xyz(0.0, 1.5, 0.0), ObjectKind::Empty)
            .with_actor(crate::actor::ActorData::new("Hunter"))
            .with_volume(CollisionVolume::cuboid(Vec3::ONE));
        let hunter = spawn_object(app.world_mut(), &hunter);
        let prey = |name: &str, x: f32| LevelObjectData { tags: vec!["Prey".into()], ..crate_at(name, Vec3::new(x, 1.5, 5.0)) };
        let a = spawn_object(app.world_mut(), &prey("A", -0.4));
        let b = spawn_object(app.world_mut(), &prey("B", 0.4));
        run(&mut app, 0.5);
        // Both in at once: the first one's event removes the other.
        put(&mut app, a, Vec3::new(-0.4, 1.5, 0.0));
        put(&mut app, b, Vec3::new(0.4, 1.5, 0.0));
        run(&mut app, 0.3);
        let seen = app.world().get::<Hunter>(hunter).unwrap().seen.clone();
        assert!(seen == ["+A"] || seen == ["+B"], "one came in, the removed one never: {seen:?}");
        let inside = ctx(&mut app, hunter).physics().overlapping();
        assert_eq!(inside.len(), 1);
    }

    #[test]
    fn static_walls_and_floors_are_not_in_volumes() {
        let mut app = test_app_with(60.0, |app: &mut App| {
            app.add_actor::<Gate>();
        });
        let mut ground = floor().with_static();
        ground.name = "Floor".into();
        spawn_object(app.world_mut(), &ground);
        let mut wall = solid(Shape::Cuboid { size: [0.2, 3.0, 4.0] }, Transform::from_xyz(1.0, 1.5, 0.0)).with_static();
        wall.name = "Wall".into();
        let wall = spawn_object(app.world_mut(), &wall);
        // OverlapAll, through the floor and into the wall.
        let gate = spawn_object(app.world_mut(), &gate("Gate", Vec3::new(0.0, 1.0, 0.0), CollisionVolume::cuboid(Vec3::new(1.5, 1.5, 1.0))));
        spawn_object(app.world_mut(), &crate_at("Crate", Vec3::new(-0.5, 0.25, 0.0)));
        run(&mut app, 0.5);
        assert_eq!(seen(&app, gate), ["+Crate"], "the crate, not the Static floor and wall");

        // The same wall not Static counts.
        let mut data = crate::level::object_data(app.world().entity(wall)).unwrap();
        data.static_geometry = false;
        crate::level::apply_object(app.world_mut(), wall, &data);
        run(&mut app, 0.3);
        assert_eq!(seen(&app, gate), ["+Crate", "+Wall"]);
    }

    #[test]
    fn volumes_count_pawns_or_tags_only_and_come_from_code() {
        let mut app = test_app_with(60.0, |app: &mut App| {
            app.add_actor::<Gate>();
        });
        spawn_object(app.world_mut(), &floor());
        let pawns = spawn_object(app.world_mut(), &gate("Pawns", Vec3::new(0.0, 1.0, 0.0), only_characters(CollisionVolume::sphere(1.5))));
        let keys = spawn_object(app.world_mut(), &gate("Keys", Vec3::new(0.0, 1.0, 0.0), CollisionVolume { only_tag: "Item".into(), ..CollisionVolume::capsule(1.5, 2.0) }));
        let mut key = crate_at("Key", Vec3::new(0.5, 1.0, 0.0));
        key.tags = vec!["Item.Key.Red".into()];
        let key = spawn_object(app.world_mut(), &key);
        spawn_object(app.world_mut(), &crate_at("Crate", Vec3::new(-0.5, 1.0, 0.0)));
        let player = spawn_object(app.world_mut(), &LevelObjectData::new("Player", Transform::from_xyz(0.0, 0.0, 0.8), ObjectKind::Player));
        run(&mut app, 0.5);
        assert_eq!(seen(&app, pawns), ["+Player"]);
        assert_eq!(seen(&app, keys), ["+Key"]);

        // From code, on an object without a class, and asked from another.
        let free = spawn_object(app.world_mut(), &crate_at("Free", Vec3::new(10.0, 1.0, 0.0)));
        put(&mut app, key, Vec3::new(10.0, 4.0, 0.5));
        run(&mut app, 0.1); // the level remembers it without a volume
        // Above the floor, which would count too.
        ctx(&mut app, pawns).physics().set_volume(free, CollisionVolume::cuboid(Vec3::splat(2.0)).at(Vec3::Y * 3.0));
        run(&mut app, 0.3);
        assert_eq!(ctx(&mut app, pawns).physics().overlapping_of(free), [key]);
        assert_eq!(seen(&app, keys), ["+Key", "-Key"]);

        // Taken away from a class: what was in it leaves.
        ctx(&mut app, pawns).physics().remove_volume(pawns);
        run(&mut app, 0.1);
        assert_eq!(seen(&app, pawns), ["+Player", "-Player"]);
        assert!(ctx(&mut app, pawns).physics().overlapping_of(player).is_empty(), "no volume");

        // Stop: the level's volumes back as they were, none from code, nothing inside.
        stop(&mut app);
        let world = app.world_mut();
        assert_eq!(world.get::<CollisionVolume>(pawns), Some(&only_characters(CollisionVolume::sphere(1.5))));
        assert!(world.get::<CollisionVolume>(free).is_none());
        assert_eq!(world.query::<&Overlaps>().iter(world).count(), 0);

        // While editing nothing is worked out.
        put(&mut app, free, Vec3::new(0.0, 1.0, 0.0));
        run(&mut app, 0.3);
        let world = app.world_mut();
        assert_eq!(world.query::<&Overlaps>().iter(world).count(), 0);
    }

    #[test]
    fn collision_filters_and_overlap_events_choose_what_counts() {
        use crate::{
            collision::{CollisionResponse::*, ObjectCollision, ProjectCollision, CHARACTER, MOVABLE, PHYSICS_OBJECT, STATIC},
            project::ProjectSettings,
        };
        let mut app = test_app_with(60.0, |app: &mut App| {
            app.add_actor::<Gate>();
        });
        let props = CollisionFilter::new("Props", MOVABLE)
            .with(STATIC, Ignore)
            .with(MOVABLE, Ignore)
            .with(CHARACTER, Ignore)
            .with(PHYSICS_OBJECT, Overlap);
        let project = ProjectSettings { collision: ProjectCollision { filters: vec![props], ..default() }, ..default() };
        app.insert_resource(project);
        spawn_object(app.world_mut(), &floor().with_static());
        let filtered = |name: &str| CollisionVolume { filter: name.into(), ..CollisionVolume::cuboid(Vec3::new(2.0, 1.0, 2.0)) };
        let props = spawn_object(app.world_mut(), &gate("Props", Vec3::Y, filtered("Props")));
        let ghosts = spawn_object(app.world_mut(), &gate("Ghosts", Vec3::Y, filtered("Ghosts")));
        let characters = spawn_object(app.world_mut(), &gate("Characters", Vec3::Y, only_characters(filtered(""))));
        spawn_object(app.world_mut(), &crate_at("Box", Vec3::new(-1.0, 0.25, 0.0)).with_physics(5.0));
        spawn_object(app.world_mut(), &crate_at("Shelf", Vec3::new(1.0, 1.0, 0.0)));
        let events = |on: bool| ObjectCollision { overlap_events: Some(on), ..default() };
        spawn_object(app.world_mut(), &LevelObjectData { collision: events(false), ..crate_at("Quiet", Vec3::new(0.0, 1.0, -1.0)) });
        spawn_object(app.world_mut(), &LevelObjectData { collision: events(true), ..crate_at("Wall", Vec3::new(1.0, 1.0, -1.5)).with_static() });
        spawn_object(app.world_mut(), &LevelObjectData::new("Player", Transform::from_xyz(0.0, 0.0, 1.0), ObjectKind::Player));
        run(&mut app, 0.5);
        assert_eq!(seen(&app, props), ["+Box"], "only the physics object");
        assert_eq!(seen(&app, characters), ["+Player"]);
        let mut everything = seen(&app, ghosts);
        everything.sort();
        // Not the floor nor Quiet: no overlap events. The Wall is Static, but has them.
        assert_eq!(everything, ["+Box", "+Player", "+Shelf", "+Wall"], "no such filter: Overlap All Movable");
    }

    #[test]
    fn components_volumes_tell_their_object_once_with_their_own_filters() {
        use crate::level::ObjectComponentData;
        let mut app = test_app_with(60.0, |app: &mut App| {
            app.add_actor::<Gate>();
        });
        spawn_object(app.world_mut(), &floor().with_static());
        // No volume of its own: three components', each with its own filter, two of them
        // overlapping; and it's solid itself.
        let mut post = solid(Shape::Cuboid { size: [0.3, 2.0, 0.3] }, Transform::from_xyz(0.0, 1.0, 0.0)).with_actor(crate::actor::ActorData::new("Gate"));
        post.name = "Post".into();
        let volume = |name: &str, x: f32, volume: CollisionVolume| {
            let mut component = ObjectComponentData::new("Collision Volume", name).unwrap();
            component.transform = (&Transform::from_xyz(x, 0.5, 0.0)).into();
            component.volume = Some(volume);
            component
        };
        let metre = CollisionVolume::cuboid(Vec3::ONE);
        post.components = vec![volume("Near", 2.0, metre.clone()), volume("Wide", 2.5, metre.clone()), volume("People", -4.0, only_characters(metre))];
        let post = spawn_object(app.world_mut(), &post);
        let crate_ = spawn_object(app.world_mut(), &crate_at("Crate", Vec3::new(8.0, 1.5, 0.0)));
        spawn_object(app.world_mut(), &LevelObjectData::new("Player", Transform::from_xyz(-4.0, 0.0, 0.0), ObjectKind::Player));
        run(&mut app, 0.5);
        assert_eq!(seen(&app, post), ["+Player"], "the characters' volume; not its own post");

        put(&mut app, crate_, Vec3::new(1.5, 1.5, 0.0));
        run(&mut app, 0.2);
        assert_eq!(seen(&app, post), ["+Player", "+Crate"], "from the first one");
        // In both, then only the second: still in.
        put(&mut app, crate_, Vec3::new(2.6, 1.5, 0.0));
        run(&mut app, 0.2);
        put(&mut app, crate_, Vec3::new(3.3, 1.5, 0.0));
        run(&mut app, 0.2);
        assert_eq!(seen(&app, post), ["+Player", "+Crate"], "told once");
        let mut overlapping = ctx(&mut app, post).physics().overlapping();
        overlapping.sort();
        assert_eq!(overlapping.len(), 2, "the player and the crate, once each: {overlapping:?}");
        // In the characters' one only: that doesn't count it.
        put(&mut app, crate_, Vec3::new(-4.0, 1.5, 0.0));
        run(&mut app, 0.2);
        assert_eq!(seen(&app, post), ["+Player", "+Crate", "-Crate"]);
        stop(&mut app);
    }
}
