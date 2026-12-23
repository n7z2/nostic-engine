//! Where a character can be put: the place to stand for a spot that's seen, found
//! while editing too, when there's no physics. It asks the same meshes physics
//! makes colliders of, with the same capsule, and lifts as play does.

use std::f32::consts::TAU;

use avian3d::{
    collision::collider::contact_query::{contact, intersection_test, time_of_impact},
    prelude::{Collider, LinearVelocity},
};
use bevy::{
    ecs::{entity::EntityHashSet, system::SystemParam},
    picking::mesh_picking::ray_cast::{MeshRayCast, MeshRayCastSettings, RayCastVisibility},
    prelude::*,
    render::primitives::Aabb,
};

use super::{lifted, Character};
use crate::{
    import::ModelCollision,
    physics::{add_if_near, has_shape, simple_triangles, triangles_near, CollisionPart, SolidMeshes},
};

/// Why there's no place to stand ([`place_to_stand`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoPlace {
    /// It isn't a character.
    NoCharacter,
    /// The ray meets nothing, as in the sky.
    NothingThere,
    /// Nothing is below the spot.
    NoFloor,
    /// They don't fit there.
    NoRoom,
}

/// Where `character` would stand for what's seen along `ray`, at its feet, or why it
/// can't. For tools, while editing too: nothing is moved, and only the level's meshes
/// are asked, other characters aren't in the way.
/// - On a floor, or a slope it can walk on: right there.
/// - On a wall, a ceiling or a slope too steep for it: on the floor below that spot,
///   out of the wall.
/// - Closer to a wall or a thing than it's wide: moved out of it, never through
///   something. Where it fits only just, as in a narrow doorway, it's there too;
///   where it doesn't, refused.
/// - Under something too low to stand under: on top of it, as it's lifted as play
///   starts. Too high for that: refused.
///
/// What's hidden (its `Visibility`) is looked through by `ray`, but counts for where
/// it stands. What has no shape in play (grass, No Collision, characters' bodies,
/// what's moved by bones) doesn't count.
///
/// Unreal: `UWorld::FindTeleportSpot`, with the trace to the spot before it.
pub fn place_to_stand(world: &mut World, character: Entity, ray: Ray3d) -> Result<Vec3, NoPlace> {
    world.run_system_cached_with(search, (character, ray)).unwrap_or(Err(NoPlace::NothingThere))
}

/// Kept to a wall where there's room, in metres.
const GAP: f32 = 0.02;

/// How often it's moved out of what's beside it, at most.
const PUSHES: usize = 8;

/// How far around what's asked for triangles are gathered, so the next question
/// nearby needs no more of them, in metres.
const AROUND: Vec3 = Vec3::new(1.0, 2.5, 1.0);

fn search(In((character, ray)): In<(Entity, Ray3d)>, mut solids: Solids, characters: Query<&Character>) -> Result<Vec3, NoPlace> {
    let size = characters.get(character).map_err(|_| NoPlace::NoCharacter)?;
    *solids.near = None; // things have moved since the last time
    solids.find_simple();
    let (point, normal) = solids.cast(ray.origin, ray.direction, RayCastVisibility::Visible).ok_or(NoPlace::NothingThere)?;
    let place = match solids.place(point, normal, size, size.radius + GAP) {
        // Tight: no more air than play itself needs.
        Err(NoPlace::NoRoom) => solids.place(point, normal, size, size.capsule_radius() + 0.001),
        found => found,
    };
    *solids.near = None;
    solids.simple.clear();
    place
}

/// The shape of triangles, their corners three by three. (One of none can't be made.)
fn trimesh(corners: Vec<Vec3>) -> Option<Collider> {
    let triangles: Vec<[u32; 3]> = (0..corners.len() as u32 / 3).map(|i| [i * 3, i * 3 + 1, i * 3 + 2]).collect();
    (!triangles.is_empty()).then(|| Collider::trimesh(corners, triangles))
}

/// The level's meshes, asked as physics would have them.
#[derive(SystemParam)]
struct Solids<'w, 's> {
    ray_cast: MeshRayCast<'w, 's>,
    assets: Res<'w, Assets<Mesh>>,
    meshes: Query<'w, 's, (Entity, &'static Mesh3d, &'static GlobalTransform, Option<&'static Aabb>)>,
    /// Collision made in Blender, which isn't drawn.
    parts: Query<'w, 's, (Entity, &'static CollisionPart, &'static GlobalTransform)>,
    solid: SolidMeshes<'w, 's>,
    near: Local<'s, Option<Near>>,
    simple: Local<'s, Vec<Simple>>,
    seen: Query<'w, 's, &'static InheritedVisibility>,
}

/// A part that's solid as a simple shape (its hull, box, ball or capsule: [`ModelCollision`],
/// or a [`CollisionPart`]), in the world's place: what's asked instead of its mesh.
struct Simple {
    mesh: Entity,
    corners: Vec<Vec3>,
    /// Its sides: the way each faces, and how far out along it it is.
    sides: Vec<(Vec3, f32)>,
}

impl Simple {
    fn new(mesh: Entity, corners: Vec<Vec3>) -> Self {
        let middle = corners.iter().sum::<Vec3>() / corners.len().max(1) as f32;
        let side = |corner: &[Vec3]| {
            let way = (corner[1] - corner[0]).cross(corner[2] - corner[0]).try_normalize()?;
            // Out of it, whichever way round its corners are (it may be mirrored).
            let way = if way.dot(corner[0] - middle) < 0.0 { -way } else { way };
            Some((way, way.dot(corner[0])))
        };
        let sides = corners.chunks_exact(3).filter_map(side).collect();
        Self { mesh, corners, sides }
    }

    /// Where a ray goes into it, how far along, and the way that side faces. None from
    /// inside, as for a mesh: no side faces what's in it.
    fn cast(&self, from: Vec3, way: Vec3) -> Option<(f32, Vec3)> {
        let (mut into, mut out) = (None, f32::MAX);
        for (side, far) in &self.sides {
            let (along, left) = (side.dot(way), far - side.dot(from));
            if along.abs() < 1e-6 {
                if left < 0.0 {
                    return None; // past that side all the way
                }
            } else if along > 0.0 {
                out = out.min(left / along);
            } else if into.is_none_or(|(into, _)| left / along > into) {
                into = Some((left / along, *side));
            }
        }
        into.filter(|(into, _)| *into >= 0.0 && *into <= out)
    }
}

/// What's in a box of the level, as one shape in the world's place: none if nothing.
struct Near {
    middle: Vec3,
    half: Vec3,
    shape: Option<Collider>,
}

impl Solids<'_, '_> {
    /// Finds the [`Simple`] parts: once for each question, before any other.
    fn find_simple(&mut self) {
        self.simple.clear();
        let drawn = self.meshes.iter().map(|(entity, mesh, at, _)| (entity, &mesh.0, at));
        for (entity, mesh, at) in drawn.chain(self.parts.iter().map(|(entity, part, at)| (entity, &part.mesh, at))) {
            let collision = self.solid.shape_for_characters(entity);
            if !collision.is_simple() {
                continue;
            }
            let at = at.compute_transform();
            let Some(corners) = self.assets.get(mesh).and_then(|mesh| simple_triangles(mesh, collision, at.scale)) else { continue };
            let at = at.with_scale(Vec3::ONE); // in the corners
            let corners: Vec<Vec3> = corners.into_iter().map(|corner| at.transform_point(corner)).collect();
            self.simple.push(Simple::new(entity, corners));
        }
    }

    fn is_simple(&self, mesh: Entity) -> bool {
        self.simple.iter().any(|simple| simple.mesh == mesh)
    }

    /// Casts a ray at the sides of meshes that face it, the nearest first or of every
    /// mesh one: which mesh, where and the way that side faces.
    fn hits(&mut self, from: Vec3, way: Dir3, visibility: RayCastVisibility, every: bool) -> Vec<(Entity, Vec3, Vec3)> {
        let simple = &self.simple;
        let solid = |mesh: Entity| {
            self.solid.shape_for_characters(mesh) != ModelCollision::None && !simple.iter().any(|simple| simple.mesh == mesh) && self.meshes.get(mesh).is_ok_and(|(_, mesh, ..)| self.assets.get(&mesh.0).is_some_and(has_shape))
        };
        let mut settings = MeshRayCastSettings::default().with_filter(&solid).with_visibility(visibility);
        if every {
            settings = settings.never_early_exit();
        }
        let hits = self.ray_cast.cast_ray(Ray3d::new(from, way), &settings);
        let mut hits: Vec<(Entity, Vec3, Vec3)> = hits.iter().map(|(mesh, hit)| (*mesh, hit.point, hit.normal)).collect();
        let before = hits.len();
        for simple in self.simple.iter() {
            if !matches!(visibility, RayCastVisibility::Any) && !self.seen.get(simple.mesh).is_ok_and(|seen| seen.get()) {
                continue;
            }
            if let Some((far, normal)) = simple.cast(from, *way) {
                hits.push((simple.mesh, from + way * far, normal));
            }
        }
        if hits.len() > before {
            hits.sort_by(|(_, a, _), (_, b, _)| a.distance_squared(from).total_cmp(&b.distance_squared(from)));
        }
        hits
    }

    /// The nearest surface that way: where, and the way it faces. Asked twice, a
    /// millimetre apart: a ray right on the line where two triangles meet can slip
    /// through between them.
    fn cast(&mut self, from: Vec3, way: Dir3, visibility: RayCastVisibility) -> Option<(Vec3, Vec3)> {
        let (right, up) = way.any_orthonormal_pair();
        let mut nearest = |from: Vec3| {
            let (_, at, normal) = *self.hits(from, way, visibility, false).first()?;
            let normal = normal.normalize_or(-*way);
            Some((at.distance(from), at, if normal.dot(*way) > 0.0 { -normal } else { normal }))
        };
        let (there, beside) = (nearest(from), nearest(from + right * 0.0007 + up * 0.0011));
        let far = |hit: &Option<(f32, Vec3, Vec3)>| hit.map_or(f32::MAX, |(far, ..)| far);
        let hit = if far(&there) <= far(&beside) + 0.01 { there } else { beside };
        hit.map(|(_, at, normal)| (at, normal))
    }

    fn floor_below(&mut self, from: Vec3) -> Result<Vec3, NoPlace> {
        self.cast(from, Dir3::NEG_Y, RayCastVisibility::Any).map(|(at, _)| at).ok_or(NoPlace::NoFloor)
    }

    /// What's in a box and around it, hidden or not, as one shape.
    fn near(&mut self, middle: Vec3, half: Vec3) -> Option<&Collider> {
        let covers = |near: &Near| ((middle - near.middle).abs() + half).cmple(near.half).all();
        if !self.near.as_ref().is_some_and(covers) {
            let half = half + AROUND;
            let mut corners = Vec::new();
            for (entity, mesh, at, bounds) in &self.meshes {
                let apart = bounds.map_or(Vec3::NEG_ONE, |bounds| {
                    let turned = at.affine().matrix3.abs() * bounds.half_extents;
                    (at.transform_point(bounds.center.into()) - middle).abs() - Vec3::from(turned) - half
                });
                if apart.max_element() <= 0.0 && self.solid.shape_for_characters(entity) != ModelCollision::None && !self.is_simple(entity) {
                    if let Some(mesh) = self.assets.get(&mesh.0) {
                        triangles_near(mesh, at, (middle, half), &mut corners);
                    }
                }
            }
            for simple in self.simple.iter() {
                for corner in simple.corners.chunks_exact(3) {
                    add_if_near([corner[0], corner[1], corner[2]], (middle, half), &mut corners);
                }
            }
            *self.near = Some(Near { middle, half, shape: trimesh(corners) });
        }
        self.near.as_ref()?.shape.as_ref()
    }

    /// [`place_to_stand`] for a spot on a surface that faces `normal`, with `apart`
    /// from the middle of the character to what's beside it.
    fn place(&mut self, point: Vec3, normal: Vec3, size: &Character, apart: f32) -> Result<Vec3, NoPlace> {
        let step = Vec3::Y * size.step_height;
        let walkable = normal.y >= size.max_slope_degrees.to_radians().cos();
        let above = if walkable {
            point + step
        } else {
            // Out of the wall, if nothing else is there.
            let from = point + normal * 0.001;
            let shape = self.near(point, Vec3::splat(apart));
            if shape.is_some_and(|shape| shape.cast_ray(Vec3::ZERO, Quat::IDENTITY, from, normal, apart, false).is_some()) {
                return Err(NoPlace::NoRoom);
            }
            point + normal * apart
        };
        let mut feet = self.floor_below(above)?;
        let mut pushes = 0;
        // (Under something too low it's on top of it that it needs room.)
        while !self.too_low(feet, size) {
            let Some(out) = self.out_of_whats_beside(feet, size, apart) else { break };
            if pushes == PUSHES || self.in_the_way(feet, out, size) {
                return Err(NoPlace::NoRoom);
            }
            pushes += 1;
            feet = self.floor_below(feet + out + step)?;
        }
        self.stands(feet, size).ok_or(NoPlace::NoRoom)
    }

    /// How far, and which way, someone standing at `feet` has to move to have
    /// `apart` to the nearest thing beside them, if it's closer.
    fn out_of_whats_beside(&mut self, feet: Vec3, size: &Character, apart: f32) -> Option<Vec3> {
        // Up the middle of them, from where what they step on is no nearer.
        let (line, middle) = upright(size.step_height + apart, size.height - size.radius);
        let shape = self.near(feet + Vec3::Y * size.height * 0.5, Vec3::new(apart, size.height * 0.5, apart))?;
        let mut out: Option<Vec3> = None;
        let mut further = |by: Vec3| {
            if by.length() > 1e-4 && out.is_none_or(|out| by.length() > out.length()) {
                out = Some(by);
            }
        };
        // All around, also what's low.
        for height in [size.step_height + 0.05, size.height * 0.6, size.height * 0.9] {
            for turn in 0..16 {
                let way = Quat::from_rotation_y(turn as f32 * TAU / 16.0) * Vec3::NEG_Z;
                let hit = shape.cast_ray(Vec3::ZERO, Quat::IDENTITY, feet + Vec3::Y * height, way, apart, false);
                let Some((far, normal)) = hit else { continue };
                let away = normal.with_y(0.0).normalize_or(-way);
                let away = if away.dot(way) > 0.0 { -away } else { away };
                further(away * (apart + way.dot(away) * far).max(0.0));
            }
        }
        // Between the rays, and to the millimetre: what's nearest to that line. (Not
        // `closest_points`, which panics where nothing is within its distance.)
        let at = feet + middle;
        let nearest = contact(&line, at, Quat::IDENTITY, shape, Vec3::ZERO, Quat::IDENTITY, apart);
        if let Some(nearest) = nearest.ok().flatten().filter(|nearest| nearest.penetration < 0.0) {
            let between = at + nearest.local_point1 - nearest.local_point2;
            let away = between.with_y(0.0);
            let needed = (apart * apart - between.y * between.y).max(0.0).sqrt();
            further(away.normalize_or_zero() * (needed - away.length()).max(0.0));
        }
        out
    }

    /// Whether something is in the way of someone at `feet` moving by `by`.
    fn in_the_way(&mut self, feet: Vec3, by: Vec3, size: &Character) -> bool {
        let (line, middle) = upright(size.step_height + 0.05, size.height * 0.9);
        let (at, half) = (feet + middle, by.abs() * 0.5 + Vec3::new(0.05, size.height * 0.5, 0.05));
        self.near(at + by * 0.5, half).is_some_and(|shape| {
            let (still, turn) = (LinearVelocity::ZERO, Quat::IDENTITY);
            time_of_impact(&line, at, turn, LinearVelocity(by), shape, Vec3::ZERO, turn, still, 1.0).is_ok_and(|hit| hit.is_some())
        })
    }

    /// Whether there's something too low to stand under right above `feet`.
    fn too_low(&mut self, feet: Vec3, size: &Character) -> bool {
        let (line, middle) = upright(size.step_height + 0.05, size.height * 0.9);
        self.meets(&line, feet + middle, size)
    }

    /// Whether `body`, no bigger than someone of `size`, touches something at `at`.
    fn meets(&mut self, body: &Collider, at: Vec3, size: &Character) -> bool {
        let half = Vec3::new(size.radius, size.height * 0.5, size.radius);
        self.near(at, half).is_some_and(|shape| {
            intersection_test(body, at, Quat::IDENTITY, shape, Vec3::ZERO, Quat::IDENTITY).unwrap_or(true)
        })
    }

    /// Whether `at` is inside something without touching it (shapes are hollow):
    /// whichever way, it's gone into from out there and there's no way in from here.
    fn inside(&mut self, at: Vec3) -> bool {
        const FAR: f32 = 200.0;
        let mut around: Option<EntityHashSet> = None;
        // (Askew, as a ray can slip through where two triangles meet, and a box's do
        // right across its middle.)
        for way in [Vec3::Y, Vec3::X, Vec3::NEG_X, Vec3::Z, Vec3::NEG_Z] {
            let Ok(way) = Dir3::new(way + Vec3::new(0.031, 0.047, 0.023)) else { continue };
            let mut met = |from: Vec3, way: Dir3| -> EntityHashSet {
                let hits = self.hits(from, way, RayCastVisibility::Any, true);
                hits.iter().filter(|(_, hit, _)| hit.distance(from) < FAR).map(|(mesh, ..)| *mesh).collect()
            };
            let mut in_to = met(at + way * FAR, -way);
            if !in_to.is_empty() {
                let out_to = met(at, way);
                in_to.retain(|mesh| !out_to.contains(mesh) && around.as_ref().is_none_or(|around| around.contains(mesh)));
            }
            if in_to.is_empty() {
                return false;
            }
            around = Some(in_to);
        }
        true
    }

    /// Where someone put at `feet` stands: there, or on top of what they'd be in, as
    /// play lifts them. None if they'd still be in something.
    fn stands(&mut self, feet: Vec3, size: &Character) -> Option<Vec3> {
        let body = size.capsule();
        let at = lifted(feet, |feet| !self.meets(&body, *feet + size.center(), size))?;
        if self.inside(at + size.center()) {
            return None;
        }
        if at.y - feet.y <= size.step_height {
            return Some(feet); // a slope, or a step beside them
        }
        self.floor_below(at).ok().filter(|floor| at.y - floor.y <= size.step_height)
    }
}

/// A line standing between two heights, for asking what's near it; and its middle.
fn upright(from: f32, to: f32) -> (Collider, Vec3) {
    let to = to.max(from + 0.02);
    (Collider::capsule(0.001, to - from), Vec3::Y * (from + to) * 0.5)
}

#[cfg(test)]
mod tests {
    use std::{f32::consts::FRAC_PI_2, time::Instant};

    use bevy::render::{
        mesh::{skinning::SkinnedMesh, Indices, PrimitiveTopology},
        render_asset::RenderAssetUsages,
    };

    use super::*;
    use crate::{
        level::{spawn_object, LevelObjectData, ObjectKind, Shape},
        testing::{floor, run, solid, stop, test_app},
        EngineMode,
    };

    /// A 40 m floor and a player at 0, 0, 8, editing.
    fn app() -> App {
        let mut app = test_app(60.0);
        stop(&mut app);
        spawn_object(app.world_mut(), &floor());
        let home = Transform::from_xyz(0.0, 0.0, 8.0);
        spawn_object(app.world_mut(), &LevelObjectData::new("Player", home, ObjectKind::Player));
        app.update();
        app
    }

    fn player(app: &mut App) -> Entity {
        let world = app.world_mut();
        world.query_filtered::<Entity, With<Character>>().single(world).unwrap()
    }

    /// Where a click on what's seen from `from` toward `to` has the player stand.
    fn click(app: &mut App, from: [f32; 3], to: [f32; 3]) -> Result<Vec3, NoPlace> {
        let (from, to) = (Vec3::from(from), Vec3::from(to));
        let (player, ray) = (player(app), Ray3d::new(from, Dir3::new(to - from).unwrap()));
        place_to_stand(app.world_mut(), player, ray)
    }

    fn stands(app: &mut App, from: [f32; 3], to: [f32; 3], at: [f32; 3]) {
        let place = click(app, from, to).unwrap();
        assert!(place.distance(at.into()) < 0.03, "{from:?} to {to:?}: {place}, not {at:?}");
    }

    /// Played from there, the physics leaves them there.
    fn stays_in_play(app: &mut App, place: Vec3) {
        let player = player(app);
        let was = *app.world().get::<Transform>(player).unwrap();
        app.world_mut().get_mut::<Transform>(player).unwrap().translation = place;
        app.world_mut().resource_mut::<NextState<EngineMode>>().set(EngineMode::Playing);
        run(app, 0.4);
        let at = app.world().get::<Transform>(player).unwrap().translation;
        assert!(at.distance(place) < 0.03, "put at {place}, then at {at}");
        stop(app);
        *app.world_mut().get_mut::<Transform>(player).unwrap() = was;
        app.update();
    }

    /// A Custom filter that ignores characters and blocks all else.
    fn walked_through() -> crate::collision::ObjectCollision {
        use crate::collision::{CollisionFilter, CollisionResponse, ObjectCollision, CHARACTER, MOVABLE};
        let own = CollisionFilter::new("", MOVABLE).with(CHARACTER, CollisionResponse::Ignore);
        ObjectCollision { filter: CollisionFilter::CUSTOM.into(), custom: Some(own), ..default() }
    }

    fn cube(size: [f32; 3], at: [f32; 3]) -> LevelObjectData {
        solid(Shape::Cuboid { size }, Transform::from_translation(at.into()))
    }

    /// An object's mesh, on itself or a part of it.
    fn mesh_of(app: &mut App, object: Entity) -> Entity {
        let world = app.world_mut();
        let mut meshes = world.query_filtered::<(Entity, Option<&ChildOf>), With<Mesh3d>>();
        let mut its = meshes.iter(world).filter(|(e, of)| *e == object || of.is_some_and(|of| of.parent() == object));
        its.next().unwrap().0
    }

    /// The floor is 40 m wide.
    #[test]
    fn where_they_stand() {
        let mut app = app();
        let slope = Transform::from_xyz(0.0, 0.0, -12.0).with_rotation(Quat::from_rotation_z(0.5));
        for object in [
            cube([1.0; 3], [5.0, 0.5, 0.0]),
            cube([4.0, 0.2, 4.0], [12.0, 3.1, 0.0]),                          // a ceiling
            cube([1.0, 6.0, 1.0], [30.0, 3.0, 0.0]),                          // beyond the floor
            cube([1.0, 3.0, 4.0], [-12.0, 1.5, 0.0]),                         // two walls, 0.5 m
            cube([1.0, 3.0, 4.0], [-13.5, 1.5, 0.0]),                         // apart
            solid(Shape::Cuboid { size: [6.0, 0.2, 4.0] }, slope),            // 29 degrees
            LevelObjectData { no_collision: true, ..cube([1.0; 3], [0.0, 0.5, 12.0]) },
            // Solid to all but characters.
            LevelObjectData { collision: walked_through(), ..cube([1.0; 3], [2.0, 0.5, 12.0]) },
            LevelObjectData { locked: true, ..cube([1.0; 3], [8.0, 0.5, 12.0]) },
            cube([2.0, 0.1, 1.0], [14.0, 0.75, 12.0]),                        // a table
            cube([0.1, 0.7, 0.1], [14.5, 0.35, 12.0]),                        // and its leg
        ] {
            spawn_object(app.world_mut(), &object);
        }
        run(&mut app, 0.1);
        for hidden in [cube([1.0; 3], [4.0, 0.5, 12.0]), cube([3.0, 5.0, 3.0], [-4.0, 2.5, 12.0])] {
            let hidden = spawn_object(app.world_mut(), &hidden);
            app.world_mut().entity_mut(hidden).insert(Visibility::Hidden);
        }
        let body = spawn_object(app.world_mut(), &cube([1.0; 3], [-8.0, 0.5, 12.0]));
        app.update();
        let body = mesh_of(&mut app, body);
        app.world_mut().entity_mut(body).insert(SkinnedMesh::default());

        stands(&mut app, [2.0, 5.0, 5.0], [2.0, 0.0, 5.0], [2.0, 0.0, 5.0]);
        stands(&mut app, [5.0, 5.0, 0.0], [5.0, 1.0, 0.0], [5.0, 1.0, 0.0]);
        // The floor right beside the cube, and the cube's side.
        stands(&mut app, [4.4, 5.0, 0.0], [4.4, 0.0, 0.0], [4.08, 0.0, 0.0]);
        stands(&mut app, [2.0, 0.8, 0.0], [5.0, 0.8, 0.0], [4.08, 0.0, 0.0]);
        // A ceiling: below it. A slope: on it.
        stands(&mut app, [12.0, 1.0, 0.0], [12.0, 3.0, 0.0], [12.0, 0.0, 0.0]);
        let on_slope = click(&mut app, [1.0, 5.0, -12.0], [1.0, 0.0, -12.0]).unwrap();
        assert!(on_slope.distance(Vec3::new(1.0, 0.66, -12.0)) < 0.01, "{on_slope}");
        // Through what's no obstacle or not seen; what's locked is a thing like others.
        stands(&mut app, [0.0, 5.0, 12.0], [0.0, 0.0, 12.0], [0.0, 0.0, 12.0]);
        stands(&mut app, [2.0, 5.0, 12.0], [2.0, 0.0, 12.0], [2.0, 0.0, 12.0]);
        // (Hidden, but it's there in play: on top of it, as they'd be lifted.)
        stands(&mut app, [4.0, 5.0, 12.0], [4.0, 0.0, 12.0], [4.0, 1.0, 12.0]);
        stands(&mut app, [8.0, 5.0, 12.0], [8.0, 0.0, 12.0], [8.0, 1.0, 12.0]);

        // Under a table, also right by its leg: on it.
        for x in [13.8, 14.4] {
            stands(&mut app, [x, 0.4, 14.0], [x, 0.0, 12.0], [x, 0.8, 12.0]);
        }
        // A body moved by bones has no shape in play.
        stands(&mut app, [-8.0, 5.0, 12.0], [-8.0, 0.0, 12.0], [-8.0, 0.0, 12.0]);

        assert_eq!(click(&mut app, [-4.0, 9.0, 12.0], [-4.0, 0.0, 12.0]), Err(NoPlace::NoRoom), "in something hidden, too high to be lifted on");
        assert_eq!(click(&mut app, [2.0, 5.0, 5.0], [2.0, 9.0, 5.0]), Err(NoPlace::NothingThere), "the sky");
        assert_eq!(click(&mut app, [25.0, 4.0, 0.0], [30.0, 4.0, 0.0]), Err(NoPlace::NoFloor));
        assert_eq!(click(&mut app, [-12.75, 5.0, 0.0], [-12.75, 0.0, 0.0]), Err(NoPlace::NoRoom));

        let world = app.world_mut();
        let thing = world.spawn(Transform::default()).id();
        assert_eq!(place_to_stand(world, thing, Ray3d::new(Vec3::Y, Dir3::NEG_Y)), Err(NoPlace::NoCharacter));
    }

    /// A ring of mountains 1.5 km away has the whole level in its box, and nothing
    /// of it is near: the click is as if it weren't there.
    #[test]
    fn mountains_around_the_level_are_no_trouble() {
        let mut app = app();
        let ring = spawn_object(app.world_mut(), &cube([1.0; 3], [0.0; 3]));
        app.update();
        let edge = |i: u32, height: f32| {
            let turn = i as f32 * TAU / 32.0;
            [turn.cos() * 1500.0, height, turn.sin() * 1500.0]
        };
        let mut corners: Vec<[f32; 3]> = (0..32).flat_map(|i| [edge(i, -100.0), edge(i, 400.0)]).collect();
        let mut indices: Vec<u32> = (0..32).flat_map(|i| [(0, 0), (1, 0), (0, 1), (1, 0), (1, 1), (0, 1)].map(|(next, up)| ((i + next) % 32) * 2 + up)).collect();
        // Triangles of no size and of no area right where they stand, as files have.
        corners.extend([[2.3, 1.0, 5.0], [2.3, 1.2, 5.0], [2.3, 1.4, 5.0]]);
        indices.extend([64, 64, 64, 64, 65, 66]);
        let mesh = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
            .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, corners)
            .with_inserted_indices(Indices::U32(indices));
        let mesh = app.world_mut().resource_mut::<Assets<Mesh>>().add(mesh);
        let part = mesh_of(&mut app, ring);
        app.world_mut().entity_mut(part).remove::<Aabb>().insert(Mesh3d(mesh));
        app.update();
        assert!(app.world().get::<Aabb>(part).unwrap().half_extents.x > 1400.0);
        // In the open, and by a wall.
        spawn_object(app.world_mut(), &cube([1.0, 3.0, 4.0], [-10.0, 1.5, 0.0]));
        app.update();
        stands(&mut app, [2.0, 5.0, 5.0], [2.0, 0.0, 5.0], [2.0, 0.0, 5.0]);
        stands(&mut app, [-9.4, 5.0, 0.0], [-9.4, 0.0, 0.0], [-9.08, 0.0, 0.0]);
        stands(&mut app, [-5.0, 1.0, 0.0], [-10.0, 1.0, 0.0], [-9.08, 0.0, 0.0]);
        // Where nothing at all is near what's seen, and off the floor.
        assert_eq!(click(&mut app, [0.0, 50.0, 0.0], [1500.0, 100.0, 0.0]), Err(NoPlace::NoFloor));
        assert_eq!(click(&mut app, [0.0, 5.0, 0.0], [0.0, 900.0, 10.0]), Err(NoPlace::NothingThere));
    }

    /// How long a click takes on a mesh of 300,000 triangles, as wide as the level
    /// and as one thing: only written down (`--nocapture`).
    #[test]
    fn a_click_on_a_big_mesh() {
        let mut app = app();
        for (what, size, at) in [("a 60 m ground", 60.0, Vec3::new(0.0, 1.0, 0.0)), ("a thing 2 m wide", 2.0, Vec3::new(5.0, 1.0, 0.0))] {
            let ground = Shape::Plane { size: [size; 2], subdivisions: 387 };
            let object = spawn_object(app.world_mut(), &solid(ground, Transform::from_translation(at)));
            app.update();
            spawn_object(app.world_mut(), &cube([0.1, 3.0, 4.0], [at.x - 0.3, 2.5, 0.0]));
            app.update();
            let part = mesh_of(&mut app, object);
            let mesh = app.world().get::<Mesh3d>(part).unwrap().0.clone();
            let triangles = app.world().resource::<Assets<Mesh>>().get(&mesh).unwrap().indices().unwrap().len() / 3;
            let start = Instant::now();
            let place = click(&mut app, [at.x, 5.0, 0.1], [at.x, 1.0, 0.1]).unwrap();
            println!("a click on {what}, {triangles} triangles: {:.1} ms", start.elapsed().as_secs_f32() * 1000.0);
            assert!(triangles > 300_000 && place.distance(at + Vec3::new(0.17, 0.0, 0.1)) < 0.02, "{place}");
            app.world_mut().despawn(object);
        }
    }

    /// A wall or a pillar: how big, where its middle is on the floor, how it's turned.
    #[derive(Clone, Copy)]
    struct Block([f32; 3], Vec2, f32);

    impl Block {
        fn object(&self) -> LevelObjectData {
            let at = Transform::from_xyz(self.1.x, self.0[1] / 2.0, self.1.y).with_rotation(Quat::from_rotation_y(self.2));
            solid(Shape::Cuboid { size: self.0 }, at)
        }

        /// How far a spot of the floor is from it; less than 0 in it. Worked out on
        /// paper, not asked of what's being tested.
        fn away(&self, at: Vec2) -> f32 {
            let (sin, cos) = self.2.sin_cos();
            let from = at - self.1;
            let local = Vec2::new(from.x * cos - from.y * sin, from.x * sin + from.y * cos);
            let out = local.abs() - Vec2::new(self.0[0], self.0[2]) / 2.0;
            out.max(Vec2::ZERO).length() + out.max_element().min(0.0)
        }
    }

    /// Where the blocks are: nothing else of the level is near.
    const CLEAR: f32 = -12.0;

    /// Clicks among `blocks`: each is refused, or has the player clear of them all,
    /// with none of them between that and the click. Gives the places.
    fn never_in_or_behind(blocks: &[Block], clicks: &[([f32; 3], [f32; 3])]) -> Vec<Option<Vec2>> {
        let mut app = app();
        for block in blocks {
            spawn_object(app.world_mut(), &block.object());
        }
        run(&mut app, 0.1);
        let click = |&(from, to): &([f32; 3], [f32; 3])| {
            let place = match click(&mut app, from, to) {
                Err(why) => return (why != NoPlace::NoRoom).then(|| panic!("{to:?}: {why:?}")),
                Ok(place) => place,
            };
            let (at, clicked) = (place.xz(), Vec3::from(to).xz());
            assert!(place.y.abs() < 0.01, "{to:?}: on the floor, not {place}");
            for block in blocks {
                let near = block.away(at);
                assert!(near > 0.38, "{to:?}: {at}, {near} from the one at {}", block.1);
                // (Not its very edge, which a click on it is at.)
                let through = (1..50).any(|i| block.away(clicked.lerp(at, i as f32 / 50.0)) < -0.005);
                assert!(!through, "{to:?}: {at}, through the one at {}", block.1);
            }
            Some(at)
        };
        let places: Vec<_> = clicks.iter().map(click).collect();
        // The physics of play agrees, on a few of them.
        let found: Vec<Vec2> = places.iter().flatten().copied().collect();
        for at in found.iter().step_by(found.len().div_ceil(3).max(1)) {
            stays_in_play(&mut app, Vec3::new(at.x, 0.0, at.y));
        }
        places
    }

    #[test]
    fn never_put_in_or_through_a_wall() {
        // Two walls, thick and thin, at last as wide as a narrow doorway; the first one's face is at -10.
        for thick in [1.0, 0.1] {
            for gap in [0.1, 0.2, 0.3, 0.4, 0.45, 0.6, 0.75, 0.76, 0.78, 0.8, 0.83, 0.9, 1.3] {
                let wall = |x: f32| Block([thick, 3.0, 4.0], Vec2::new(x, CLEAR), 0.0);
                let blocks = [wall(-10.0 - thick / 2.0), wall(-10.0 + gap + thick / 2.0)];
                let floor = [0.2, 0.5, 0.8].map(|part| -10.0 + gap * part).map(|x| ([x, 5.0, CLEAR], [x, 0.0, CLEAR]));
                let faces = [-10.0, -10.0 + gap].map(|x| ([-10.0 + gap / 2.0, 1.5, CLEAR], [x, 1.2, CLEAR]));
                let places = never_in_or_behind(&blocks, &[&floor[..], &faces[..]].concat());
                let fits = gap > 0.77; // (their capsule in play is 0.385 m)
                assert!(places.iter().all(|place| place.is_some() == fits), "{thick} thick, {gap} apart: {places:?}");
            }
        }
    }

    #[test]
    fn never_put_in_or_through_a_corner_or_a_pillar() {
        let floor = |x: std::ops::Range<i32>, z: std::ops::Range<i32>| -> Vec<_> {
            let spots = x.flat_map(|x| z.clone().map(move |z| (x as f32 * 0.1 - 10.0, z as f32 * 0.1 + CLEAR)));
            spots.map(|(x, z)| ([x, 5.0, z], [x, 0.0, z])).collect()
        };
        let free = |blocks: &[Block], clicks: Vec<([f32; 3], [f32; 3])>| {
            let clicks: Vec<_> = clicks.into_iter().filter(|(_, to)| blocks.iter().all(|b| b.away(Vec3::from(*to).xz()) > 0.01)).collect();
            let found = never_in_or_behind(blocks, &clicks).iter().flatten().count();
            assert!(clicks.len() > 40 && found * 4 > clicks.len(), "{found} of {}", clicks.len());
        };
        // Two thin walls meeting at an angle, the clicks on both sides of them.
        for angle in [0.4_f32, 0.8, FRAC_PI_2, 2.2] {
            let walls = [0.0, angle].map(|turn| {
                let along = Vec2::new(turn.cos(), -turn.sin());
                Block([4.0, 3.0, 0.1], Vec2::new(-10.0, CLEAR) + along * 2.0, turn)
            });
            free(&walls, floor(-5..25, -20..8));
        }
        // A pillar by a wall, thinner than the player is and thicker.
        for thick in [0.06, 0.3, 1.0] {
            for gap in [0.1, 0.3, 0.6, 1.0] {
                let wall = Block([0.1, 3.0, 4.0], Vec2::new(-10.05, CLEAR), 0.0);
                let pillar = Block([thick, 3.0, thick], Vec2::new(-10.0 + gap + thick / 2.0, CLEAR), 0.3);
                free(&[wall, pillar], floor(0..22, -9..9));
            }
        }
    }

    /// In a model solid as a box or a hull nobody can stand, though its inside is seen:
    /// also one that's mirrored.
    #[test]
    fn never_put_in_a_model_thats_solid_all_through() {
        use crate::import::{ModelCollision, ModelImport, ModelImports};
        for collision in [ModelCollision::Box, ModelCollision::Hull] {
            for mirrored in [1.0, -1.0] {
                let mut app = app();
                let mesh = Mesh::from(Cuboid::new(4.0, 3.0, 4.0)).translated_by(Vec3::Y * 1.5);
                let mesh = app.world_mut().resource_mut::<Assets<Mesh>>().add(mesh);
                let files = app.world_mut().get_resource_or_init::<ModelImports>().clone();
                files.remember(&"shed.glb".into(), &ModelImport { collision, ..default() });
                let kind = ObjectKind::Model { path: "shed.glb".into(), animated: false, autoplay: None };
                let at = Transform::from_xyz(5.0, 0.0, 0.0).with_scale(Vec3::new(mirrored, 1.0, 1.0));
                let shed = spawn_object(app.world_mut(), &LevelObjectData::new("Shed", at, kind));
                app.world_mut().entity_mut(shed).with_child((Mesh3d(mesh), Transform::default()));
                spawn_object(app.world_mut(), &cube([1.0, 0.02, 1.0], [5.0, 0.01, 0.0]));
                app.update();
                let what = format!("{collision:?} {mirrored}");
                assert_eq!(click(&mut app, [5.0, 2.0, 1.5], [5.0, 0.0, 0.0]), Err(NoPlace::NoRoom), "{what}: on the rug in it");
                let on_top = click(&mut app, [5.0, 8.0, 1.5], [5.0, 3.0, 0.5]).unwrap();
                assert!((on_top.y - 3.0).abs() < 0.03, "{what}: {on_top}");
            }
        }
    }
}
