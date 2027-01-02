//! Rays, the player's view, bounds, overlaps and taking objects out of
//! collision: the general functions a game builds "use with E", picking up and
//! the like from (rule 13). Guide: `docs/manual/ActorContext.md`, "physics",
//! "camera" and "transform".

use avian3d::prelude::{Collider, LayerMask, SpatialQueryFilter, SpatialQueryPipeline};
use bevy::{ecs::entity_disabling::Disabled, prelude::*, render::mesh::MeshAabb};

use super::group::{CameraGroup, PhysicsGroup, TransformGroup};
use crate::{
    character::{Character, Pawn},
    collision::{resolved_of, CollisionChannels, CollisionResponse, CHARACTER_LAYER, SIGHT, SIGHT_LAYER},
    level::{LevelObject, Tags},
    physics::{object_of, ColliderOwner, NotSolid},
    shadows::Effect,
    player::{eye_ray, PlayerCamera, PlayerController},
};

/// What a ray hit ([`PhysicsGroup::cast_ray`]), what a class's object hit or was hit by
/// (`on_hit`: the other object) and the floor a character stands on
/// ([`super::group::MovementGroup::floor`]). Unreal: `FHitResult`.
#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    /// The level object hit: its root, as in the Outliner, not one of its meshes
    /// or colliders.
    pub object: Entity,
    /// Where it was hit.
    pub point: Vec3,
    /// Which way the surface it hit faces, length 1: for `on_hit`, the way the other
    /// pushed this one.
    pub normal: Vec3,
    /// How far from the start of the ray; 0 for `on_hit` and a floor.
    pub distance: f32,
    /// The object's tags, as in its Details.
    pub tags: Vec<String>,
    /// The physics material of the part it hit (its path in `assets/`), empty for none
    /// ([`crate::physics::material`]). Unreal: `FHitResult::PhysMaterial`.
    pub physics_material: String,
    /// That physics material's surface type (Wood, Metal...), "Default" for none or one
    /// that names none. Unreal: `UGameplayStatics::GetSurfaceType`.
    pub surface: String,
    /// That physics material's number for this play, 0 for none: how C++ is told it.
    pub(crate) physics_material_number: u32,
}

/// The level object a collider belongs to, as in the Outliner; also when it's
/// attached to something.
pub(super) fn root_of(world: &World, collider: Entity) -> Entity {
    let owner = world.get::<ColliderOwner>(collider).map_or(collider, |owner| owner.0);
    object_of(owner, |e| world.get::<ChildOf>(e).map(ChildOf::parent), |e| world.get::<LevelObject>(e).is_some())
}

/// The first thing along a ray that blocks rays of the kind `ray` (a layer:
/// [`crate::collision::SIGHT_LAYER`]...), leaving out the objects in `ignore` and
/// destroyed ones.
pub(crate) fn cast(world: &World, from: Vec3, direction: Vec3, max: f32, ignore: &[Entity], ray: LayerMask) -> Option<Hit> {
    let direction = Dir3::new(direction).ok()?;
    let pipeline = world.get_resource::<SpatialQueryPipeline>()?;
    let wanted = |collider: Entity| {
        let root = root_of(world, collider);
        !ignore.contains(&root) && world.get::<Disabled>(root).is_none()
    };
    let filter = SpatialQueryFilter::from_mask(ray);
    let hit = pipeline.cast_ray_predicate(from, direction, max, true, &filter, &wanted)?;
    Some(hit_on(world, hit.entity, from + direction * hit.distance, hit.normal, hit.distance))
}

/// A [`Hit`] on the collider `collider` at `point`: its object (the root), that one's tags
/// and what the collider is made of.
pub(crate) fn hit_on(world: &World, collider: Entity, point: Vec3, normal: Vec3, distance: f32) -> Hit {
    let object = root_of(world, collider);
    let (physics_material_number, physics_material, surface) = crate::physics::material::hit_surface(world, collider);
    Hit {
        object,
        point,
        normal: normal.normalize_or_zero(),
        distance,
        tags: world.get::<Tags>(object).map(|t| t.0.clone()).unwrap_or_default(),
        physics_material,
        surface,
        physics_material_number,
    }
}

/// A box around an object, lined up with the world's axes:
/// [`TransformGroup::bounds_of`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Bounds {
    pub center: Vec3,
    /// From the center to a side, along each axis: half the size.
    pub half_size: Vec3,
}

/// Where an entity is in the world, from its own and its parents' transforms:
/// right even before the engine works out `GlobalTransform` at the end of the frame.
pub(crate) fn world_transform(world: &World, entity: Entity) -> Transform {
    let mut transform = world.get::<Transform>(entity).copied().unwrap_or_default();
    let mut at = entity;
    while let Some(parent) = world.get::<ChildOf>(at) {
        at = parent.parent();
        if let Some(up) = world.get::<Transform>(at) {
            transform = up.mul_transform(transform);
        }
    }
    transform
}

/// The player's eyes, turned where they look, and whether that's their view (first
/// person), as they are this moment: the camera and its arm only follow after the
/// actors, so they're a frame behind until then.
pub(super) fn eyes_now(world: &mut World) -> Option<(Transform, bool)> {
    let mut players = world.query::<(&Transform, &Character, &Pawn, &PlayerController)>();
    let (transform, character, pawn, player) = players.iter(world).next()?;
    let (eye, _) = eye_ray(transform, character, pawn);
    let look = Quat::from_euler(EulerRot::YXZ, pawn.yaw, pawn.pitch, 0.0);
    Some((Transform::from_translation(eye).with_rotation(look), player.first_person()))
}

/// [`CameraGroup::view_point`].
fn view_point(world: &mut World) -> Transform {
    if let Some((eyes, true)) = eyes_now(world) {
        return eyes;
    }
    // Its place in the world: game code may have attached it to something.
    let mut views = world.query_filtered::<Entity, With<PlayerCamera>>();
    let view = views.iter(world).next();
    view.map(|view| world_transform(world, view)).unwrap_or_default()
}

impl TransformGroup<'_, '_> {
    /// The box its meshes fill in the world: how big a thing is, where its
    /// bottom is. Nothing if it has no meshes yet (a model still loading) or is
    /// gone. Particles and what's attached to it are left out. Unreal:
    /// `AActor::GetActorBounds`.
    pub fn bounds_of(self, of: Entity) -> Option<Bounds> {
        let world = &*self.ctx.ecs;
        world.get_entity(of).ok()?;
        let meshes = world.get_resource::<Assets<Mesh>>()?;
        let mut parts = vec![of];
        let (mut low, mut high) = (Vec3::INFINITY, Vec3::NEG_INFINITY);
        while let Some(part) = parts.pop() {
            if world.get::<Effect>(part).is_some() {
                continue;
            }
            let own = |e: &Entity| world.get::<LevelObject>(*e).is_none();
            parts.extend(world.get::<Children>(part).into_iter().flat_map(|c| c.iter()).filter(own));
            let Some(mesh) = world.get::<Mesh3d>(part).and_then(|m| meshes.get(&m.0)) else { continue };
            let Some(aabb) = mesh.compute_aabb() else { continue };
            let place = world_transform(world, part);
            let (centre, half) = (Vec3::from(aabb.center), Vec3::from(aabb.half_extents));
            for corner in 0..8 {
                let sign = Vec3::new(
                    if corner & 1 == 0 { -1.0 } else { 1.0 },
                    if corner & 2 == 0 { -1.0 } else { 1.0 },
                    if corner & 4 == 0 { -1.0 } else { 1.0 },
                );
                let point = place.transform_point(centre + half * sign);
                (low, high) = (low.min(point), high.max(point));
            }
        }
        (low.x <= high.x).then(|| Bounds { center: (low + high) / 2.0, half_size: (high - low) / 2.0 })
    }

}

impl PhysicsGroup<'_, '_> {
    /// The solid objects in a box: is there room to put something down, is
    /// anyone in a doorway. `half_size` is half the box's size along each of
    /// its axes, turned by `rotation`. Characters count; this actor's own
    /// object, those in `ignore`, removed ones and those that aren't solid (whose
    /// collision filter doesn't block characters) are left out. Nearest first. Models collide by their surface, so a box wholly
    /// inside one, not touching it, isn't in it. Unreal:
    /// `UKismetSystemLibrary::BoxOverlapActors`.
    pub fn overlap_box(self, center: Vec3, half_size: Vec3, rotation: Quat, ignore: &[Entity]) -> Vec<Entity> {
        let me = self.ctx.entity;
        let world = &*self.ctx.ecs;
        let Some(pipeline) = world.get_resource::<SpatialQueryPipeline>() else { return Vec::new() };
        let size = (half_size.abs() * 2.0).max(Vec3::splat(0.001));
        let shape = Collider::cuboid(size.x, size.y, size.z);
        let mut found: Vec<Entity> = Vec::new();
        for collider in pipeline.shape_intersections(&shape, center, rotation, &SpatialQueryFilter::default()) {
            let object = root_of(world, collider);
            // Solid: what a character would bump into.
            let not_solid = resolved_of(world, object).response_to(CHARACTER_LAYER) != CollisionResponse::Block;
            let left_out = not_solid || object == me || ignore.contains(&object) || world.get::<Disabled>(object).is_some();
            if !left_out && !found.contains(&object) {
                found.push(object);
            }
        }
        let away = |e: &Entity| world_transform(world, *e).translation.distance_squared(center);
        found.sort_by(|a, b| away(a).total_cmp(&away(b)));
        found
    }

    /// The first solid thing on the line from `start` to `end`: what the player
    /// looks at (from `ctx.camera().view_point()`), whether a shot hits, what's
    /// below. A Sight ray: what Blocks Sight in its collision filter stops it
    /// (window bars may not). This actor's own object, those in `ignore`,
    /// removed ones and those that aren't solid are left out; characters count.
    /// Nothing if it hits nothing, or `start` and `end` are the same. What it hit
    /// is made of comes with it ([`Hit::physics_material`], [`Hit::surface`]). Unreal:
    /// `UWorld::LineTraceSingleByChannel` on Visibility with
    /// `FCollisionQueryParams::AddIgnoredActors` (and Blueprint's "Ignore Self"),
    /// `bReturnPhysicalMaterial` always on.
    pub fn cast_ray(self, start: Vec3, end: Vec3, ignore: &[Entity]) -> Option<Hit> {
        self.cast_ray_of_kind(start, end, SIGHT, ignore)
    }

    /// As [`Self::cast_ray`], for a ray of the kind `kind`: "Sight", "Camera" or
    /// one of Project Settings > Collision. What Blocks that kind stops it. A
    /// kind there's none of is cast as Sight, said in the log. Unreal:
    /// `UWorld::LineTraceSingleByChannel` with a trace channel.
    pub fn cast_ray_of_kind(self, start: Vec3, end: Vec3, kind: &str, ignore: &[Entity]) -> Option<Hit> {
        let mut left_out = ignore.to_vec();
        left_out.push(self.ctx.entity);
        let line = end - start;
        let world = &*self.ctx.ecs;
        let layer = world.get_resource::<CollisionChannels>().and_then(|c| c.ray_layer(kind)).unwrap_or_else(|| {
            if kind.trim() != SIGHT {
                bevy::log::warn_once!("No ray kind called \"{}\" (Project Settings > Collision): cast as Sight", kind.trim());
            }
            SIGHT_LAYER
        });
        cast(world, start, line, line.length(), &left_out, layer)
    }

    /// Whether the object collides, until play stops: not, and the player
    /// walks through it and rays miss it (a thing being carried). A physics
    /// prop that doesn't collide falls through the floor. Unreal:
    /// `AActor::SetActorEnableCollision`.
    pub fn set_collision_enabled(self, of: Entity, enabled: bool) {
        let Ok(mut object) = self.ctx.ecs.get_entity_mut(of) else { return };
        if enabled {
            object.remove::<NotSolid>();
        } else {
            object.insert(NotSolid);
        }
    }
}

impl CameraGroup<'_, '_> {
    /// Where the player's view is and the way it faces (its `forward()`): to
    /// keep something in front of it. In first person, the player's eyes.
    /// Identity if there's no view. Unreal: `AController::GetPlayerViewPoint`.
    pub fn view_point(self) -> Transform {
        view_point(self.ctx.ecs)
    }

    /// How far behind the player's eyes their view is, in metres: 0 is first
    /// person (the view at the eyes), more is third person, the view on an arm
    /// behind them, pulled in where something's in the way. 0 if there's no
    /// player. Unreal: `USpringArmComponent::TargetArmLength`.
    pub fn arm_length(self) -> f32 {
        let world = &mut *self.ctx.ecs;
        let mut players = world.query::<&PlayerController>();
        players.iter(world).next().map_or(0.0, |p| p.arm_length)
    }

    /// Puts the player's view that far behind their eyes, from the next frame;
    /// below 0 counts as 0. It stays until changed, also after play stops.
    /// Nothing if there's no player. Unreal: setting `TargetArmLength`.
    pub fn set_arm_length(self, metres: f32) {
        let world = &mut *self.ctx.ecs;
        let mut players = world.query::<&mut PlayerController>();
        if let Some(mut player) = players.iter_mut(world).next() {
            player.arm_length = if metres.is_nan() { 0.0 } else { metres.max(0.0) };
        }
    }

    /// How far down the player can look, in radians below level (less than 0):
    /// where [`motion.add_pitch_input`](super::group::MotionGroup::add_pitch_input)
    /// stops. Just short of straight down (-89.9°) unless set; 0 if there's no
    /// player. Unreal: `APlayerCameraManager::ViewPitchMin`.
    pub fn view_pitch_min(self) -> f32 {
        self.player_controller(|p| p.view_pitch_min)
    }

    /// How far up the player can look, in radians: just short of straight up
    /// (89.9°) unless set; 0 if there's no player. Unreal:
    /// `APlayerCameraManager::ViewPitchMax`.
    pub fn view_pitch_max(self) -> f32 {
        self.player_controller(|p| p.view_pitch_max)
    }

    /// Lets the player look from `min` to `max` radians (down is less than 0),
    /// kept within straight down and up, the lower taken as `min`; where they
    /// look now is brought within them. It stays until changed. Nothing if
    /// there's no player, or for NaN. Unreal: setting `ViewPitchMin` and
    /// `ViewPitchMax` on the player camera manager.
    pub fn set_view_pitch_limits(self, min: f32, max: f32) {
        let world = &mut *self.ctx.ecs;
        let mut players = world.query::<(&mut PlayerController, &mut Pawn)>();
        if let Some((mut player, mut pawn)) = players.iter_mut(world).next() {
            player.set_view_pitch_limits(min, max);
            pawn.pitch = pawn.pitch.clamp(player.view_pitch_min, player.view_pitch_max);
        }
    }

    fn player_controller(self, read: impl FnOnce(&PlayerController) -> f32) -> f32 {
        let world = &mut *self.ctx.ecs;
        let mut players = world.query::<&PlayerController>();
        players.iter(world).next().map_or(0.0, read)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        actor::ActorContext,
        level::{spawn_object, LevelObjectData, ObjectKind, Shape},
        testing::{floor, run, solid, stop, test_app},
    };

    fn boxed(name: &str, at: Vec3, tags: &[&str]) -> LevelObjectData {
        let mut data = solid(Shape::Cuboid { size: [1.0; 3] }, Transform::from_translation(at));
        data.name = name.into();
        data.tags = tags.iter().map(|t| t.to_string()).collect();
        data
    }

    #[test]
    fn rays_hit_the_first_object_and_leave_out_some() {
        let mut app = test_app(60.0);
        let near = spawn_object(app.world_mut(), &boxed("Near", Vec3::new(0.0, 1.0, -3.0), &["Crate"]));
        let far = spawn_object(app.world_mut(), &boxed("Far", Vec3::new(0.0, 1.0, -6.0), &[]));
        let me = spawn_object(app.world_mut(), &boxed("Me", Vec3::new(0.0, 1.0, 0.0), &[]));
        run(&mut app, 0.2);
        let world = app.world_mut();
        let mut ctx = ActorContext { ecs: world, entity: me };
        let from = Vec3::new(0.0, 1.0, 0.0);

        let ahead = |metres: f32| from + Vec3::NEG_Z * metres;

        let hit = ctx.physics().cast_ray(from, ahead(10.0), &[]).expect("the near box");
        assert_eq!((hit.object, hit.tags.clone()), (near, vec!["Crate".to_string()]), "not itself");
        assert!((hit.distance - 2.5).abs() < 0.01, "{hit:?}");
        assert!(hit.point.abs_diff_eq(Vec3::new(0.0, 1.0, -2.5), 0.01) && hit.normal.abs_diff_eq(Vec3::Z, 0.01));

        assert_eq!(ctx.physics().cast_ray(from, ahead(2.0), &[]), None, "ends before it");
        assert_eq!(ctx.physics().cast_ray(from, ahead(10.0), &[near]).map(|h| h.object), Some(far));
        assert_eq!(ctx.physics().cast_ray(from, from, &[]), None, "no length");
        assert_eq!(ctx.physics().cast_ray(from, Vec3::NAN, &[]), None, "nowhere");
        let back = ctx.physics().cast_ray(ahead(10.0), from, &[]).expect("the far box, from behind it");
        assert_eq!(back.object, far);
        assert!((back.distance - 3.5).abs() < 0.01 && back.normal.abs_diff_eq(Vec3::NEG_Z, 0.01), "{back:?}");
        ctx.world().despawn(near);
        assert_eq!(ctx.physics().cast_ray(from, ahead(10.0), &[]).map(|h| h.object), Some(far), "destroyed");
    }

    /// A ray tells the physics material of what it hit and its surface type: the object's
    /// own, else the one of the material file its part shows (an instance's its parent's);
    /// "Default" for none, or one there's no file of.
    #[test]
    fn rays_tell_the_physics_material_and_surface_they_hit() {
        use crate::{
            actor::DataAssets,
            material::{MaterialAsset, MaterialFiles, SHAPE_SLOT},
            physics::material::{given, DEFAULT_SURFACE},
        };
        let mut app = test_app(60.0);
        let (wood, metal) = ("Physics/Wood.physmat.ron", "Physics/Metal.physmat.ron");
        app.world_mut().resource_mut::<DataAssets>().read_instead(given(&[(wood, "(surface: \"Wood\")"), (metal, "(friction: 0.3, surface: \"Metal\")")]));
        let oak = MaterialAsset { physics_material: Some(wood.into()), ..Default::default() };
        MaterialFiles::insert_read(app.world_mut(), "Materials/Oak.material.ron", oak);
        MaterialFiles::insert_read(app.world_mut(), "Materials/Dark Oak.material.ron", MaterialAsset::instance_of("Materials/Oak.material.ron"));
        let showing = |name: &str, z: f32, material: &str| {
            let mut data = boxed(name, Vec3::new(0.0, 1.0, z), &[]);
            data.materials.insert(SHAPE_SLOT.into(), material.into());
            data
        };
        let mut steel = showing("Steel", -3.0, "Materials/Oak.material.ron");
        steel.collision.physics_material = metal.into();
        let steel = spawn_object(app.world_mut(), &steel);
        let oak = spawn_object(app.world_mut(), &showing("Oak", -6.0, "Materials/Oak.material.ron"));
        let dark = spawn_object(app.world_mut(), &showing("Dark Oak", -9.0, "Materials/Dark Oak.material.ron"));
        let mut glue = boxed("Glue", Vec3::new(0.0, 1.0, -12.0), &[]);
        glue.collision.physics_material = "Physics/Glue.physmat.ron".into();
        let glue = spawn_object(app.world_mut(), &glue);
        let plain = spawn_object(app.world_mut(), &boxed("Plain", Vec3::new(0.0, 1.0, -15.0), &[]));
        let me = spawn_object(app.world_mut(), &boxed("Me", Vec3::new(0.0, 1.0, 0.0), &[]));
        run(&mut app, 0.2);
        let mut ctx = ActorContext { ecs: app.world_mut(), entity: me };
        let from = Vec3::new(0.0, 1.0, 0.0);
        let mut ignore = Vec::new();
        let mut told = Vec::new();
        for _ in 0..5 {
            let hit = ctx.physics().cast_ray(from, from + Vec3::NEG_Z * 20.0, &ignore).expect("a box");
            ignore.push(hit.object);
            told.push((hit.object, hit.physics_material, hit.surface));
        }
        let (wood, metal) = (wood.to_owned(), metal.to_owned());
        let default = || (String::new(), DEFAULT_SURFACE.to_owned());
        assert_eq!(told[0], (steel, metal, "Metal".into()), "its own, over its material's");
        assert_eq!(told[1], (oak, wood.clone(), "Wood".into()), "its material's");
        assert_eq!(told[2], (dark, wood, "Wood".into()), "an instance's parent's");
        assert_eq!(told[3], (glue, default().0, default().1), "one there's no file of");
        assert_eq!(told[4], (plain, default().0, default().1));
        stop(&mut app);
        assert_eq!(app.world().resource::<crate::physics::material::PhysicsMaterials>().paths().count(), 0, "let go at Stop");
    }

    #[test]
    fn yaw_and_pitch_inputs_turn_the_view_within_its_pitch_limits() {
        use std::f32::consts::FRAC_PI_2;
        let mut app = test_app(60.0);
        let player = spawn_object(app.world_mut(), &LevelObjectData::new("Player", Transform::IDENTITY, ObjectKind::Player));
        let other = spawn_object(app.world_mut(), &LevelObjectData::new("Other", Transform::IDENTITY, ObjectKind::Mannequin));
        app.world_mut().entity_mut(other).insert(Pawn::default());
        let lamp = spawn_object(app.world_mut(), &boxed("Lamp", Vec3::Y, &[]));
        run(&mut app, 0.1);
        let ahead = |app: &mut App, who: Entity| {
            let mut ctx = ActorContext { ecs: app.world_mut(), entity: who };
            ctx.motion().control_rotation() * Vec3::NEG_Z
        };
        let mut ctx = ActorContext { ecs: app.world_mut(), entity: player };
        assert!((ctx.camera().view_pitch_max() - 89.9f32.to_radians()).abs() < 1e-6, "Unreal's limits unless set");
        assert_eq!(ctx.camera().view_pitch_min(), -ctx.camera().view_pitch_max());
        ctx.motion().add_yaw_input(FRAC_PI_2 / 2.0);
        ctx.motion().add_yaw_input(FRAC_PI_2 / 2.0);
        assert!(ahead(&mut app, player).abs_diff_eq(Vec3::X, 1e-5), "a quarter turn right, the inputs added up");

        // Up and down, within the limits set.
        let mut ctx = ActorContext { ecs: app.world_mut(), entity: player };
        ctx.motion().add_pitch_input(0.3);
        assert!((ctx.get::<Pawn>(player).unwrap().pitch - 0.3).abs() < 1e-6, "more than 0 looks up");
        ctx.camera().set_view_pitch_limits(0.2, -1.0);
        assert_eq!((ctx.camera().view_pitch_min(), ctx.camera().view_pitch_max()), (-1.0, 0.2), "the lower first");
        assert_eq!(ctx.get::<Pawn>(player).unwrap().pitch, 0.2, "brought within them");
        ctx.motion().add_pitch_input(-5.0);
        assert_eq!(ctx.get::<Pawn>(player).unwrap().pitch, -1.0);
        ctx.camera().set_view_pitch_limits(-3.0, f32::NAN);
        assert_eq!(ctx.camera().view_pitch_min(), -1.0, "NaN left out");
        ctx.camera().set_view_pitch_limits(-3.0, 3.0);
        assert_eq!((ctx.camera().view_pitch_min(), ctx.camera().view_pitch_max()), (-FRAC_PI_2, FRAC_PI_2), "at most straight");
        ctx.motion().add_yaw_input(f32::NAN);
        ctx.motion().add_pitch_input(f32::INFINITY);
        assert!(ahead(&mut app, player).is_finite());

        // Another pawn stops just short of straight up; not a pawn, nothing.
        let mut ctx = ActorContext { ecs: app.world_mut(), entity: other };
        ctx.motion().add_pitch_input(4.0);
        assert!((ctx.get::<Pawn>(other).unwrap().pitch - 89.9f32.to_radians()).abs() < 1e-6);
        let mut ctx = ActorContext { ecs: app.world_mut(), entity: lamp };
        ctx.motion().add_yaw_input(1.0);
        ctx.motion().add_pitch_input(1.0);
        assert_eq!(ctx.motion().control_rotation(), Quat::IDENTITY);
    }

    #[test]
    fn the_player_looks_and_things_stop_being_solid() {
        let mut app = test_app(60.0);
        app.world_mut().spawn((Transform::default(), PlayerCamera));
        let player = LevelObjectData::new("Player", Transform::IDENTITY, ObjectKind::Player);
        spawn_object(app.world_mut(), &floor());
        let player = spawn_object(app.world_mut(), &player);
        let crate_ = spawn_object(app.world_mut(), &boxed("Crate", Vec3::new(0.0, 1.5, -2.0), &["Pickup"]));
        run(&mut app, 0.3);
        // What the player looks at: from the view point, leaving out the player.
        let look = |app: &mut App, max: f32| {
            let mut ctx = ActorContext { ecs: app.world_mut(), entity: player };
            let view = ctx.camera().view_point();
            ctx.physics().cast_ray(view.translation, view.translation + view.forward() * max, &[])
        };
        let hit = look(&mut app, 3.0).expect("the crate in front of the eyes");
        assert_eq!((hit.object, hit.tags), (crate_, vec!["Pickup".to_string()]));
        assert_eq!(look(&mut app, 1.0), None);
        let mut ctx = ActorContext { ecs: app.world_mut(), entity: crate_ };
        let view = ctx.camera().view_point();
        let eyes = ctx.transform().location_of(player).unwrap() + Vec3::Y * ctx.get::<Character>(player).unwrap().eye_height;
        assert!(view.translation.abs_diff_eq(eyes, 0.01), "{view:?}");
        assert!(view.forward().abs_diff_eq(Vec3::NEG_Z, 0.01));

        ctx.physics().set_collision_enabled(crate_, false);
        run(&mut app, 0.1);
        assert_eq!(look(&mut app, 3.0), None, "not solid: rays miss it");
        let mut ctx = ActorContext { ecs: app.world_mut(), entity: crate_ };
        ctx.physics().set_collision_enabled(crate_, true);
        run(&mut app, 0.1);
        assert_eq!(look(&mut app, 3.0).map(|h| h.object), Some(crate_));
        let mut ctx = ActorContext { ecs: app.world_mut(), entity: crate_ };

        ctx.physics().set_collision_enabled(crate_, false);
        stop(&mut app);
        assert!(app.world().get::<NotSolid>(crate_).is_none(), "solid again after Stop");
    }

    #[test]
    fn the_view_point_of_an_attached_camera_is_its_place_in_the_world() {
        let mut app = test_app(60.0);
        let drone = spawn_object(app.world_mut(), &boxed("Drone", Vec3::new(5.0, 2.0, 0.0), &[]));
        let quarter = Quat::from_rotation_y(std::f32::consts::FRAC_PI_2);
        app.world_mut().get_mut::<Transform>(drone).unwrap().rotation = quarter;
        let camera = app.world_mut().spawn((Transform::from_xyz(0.0, 1.0, -1.0), PlayerCamera, ChildOf(drone))).id();
        // Not seen from a player's eyes: there's none.
        let mut ctx = ActorContext { ecs: app.world_mut(), entity: drone };
        let view = ctx.camera().view_point();
        assert!(view.translation.abs_diff_eq(Vec3::new(4.0, 3.0, 0.0), 1e-5), "{view:?}");
        assert!(view.forward().abs_diff_eq(Vec3::NEG_X, 1e-5), "turned with the drone: {view:?}");
        app.world_mut().entity_mut(camera).remove::<ChildOf>();
        let mut ctx = ActorContext { ecs: app.world_mut(), entity: drone };
        assert_eq!(ctx.camera().view_point(), Transform::from_xyz(0.0, 1.0, -1.0));
    }

    #[test]
    fn tags_added_while_playing_go_on_stop() {
        let mut app = test_app(60.0);
        let door = spawn_object(app.world_mut(), &boxed("Door", Vec3::ZERO, &["Door"]));
        run(&mut app, 0.1);
        let mut ctx = ActorContext { ecs: app.world_mut(), entity: door };
        ctx.tags().add(door, "Open");
        ctx.tags().add(door, " Open ");
        assert_eq!(ctx.tags().all(door), ["Door", "Open"]);
        ctx.tags().remove(door, "Door");
        assert_eq!(ctx.tags().all(door), ["Open"]);
        ctx.tags().remove(door, "Open");
        assert!(ctx.get::<Tags>(door).is_none());
        ctx.tags().add(door, "Open");
        stop(&mut app);
        assert_eq!(app.world().get::<Tags>(door).map(|t| t.0.clone()), Some(vec!["Door".to_string()]));
    }

    #[test]
    fn adding_and_removing_a_tag_leaves_the_others_as_they_are() {
        let mut app = test_app(60.0);
        // Empty and repeated, as Details may leave them (Unreal's Tags array).
        let thing = spawn_object(app.world_mut(), &boxed("Thing", Vec3::ZERO, &["A", "", "A"]));
        run(&mut app, 0.1);
        let mut ctx = ActorContext { ecs: app.world_mut(), entity: thing };
        ctx.tags().add(thing, "B");
        assert_eq!(ctx.tags().all(thing), ["A", "", "A", "B"]);
        ctx.tags().add(thing, "A");
        ctx.tags().add(thing, " ");
        assert_eq!(ctx.tags().all(thing), ["A", "", "A", "B"], "it has A; an empty one isn't added");
        ctx.tags().remove(thing, "B");
        assert_eq!(ctx.tags().all(thing), ["A", "", "A"]);
    }
}
