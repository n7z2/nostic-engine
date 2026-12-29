//! Building a level's navigation mesh, as Unreal's Recast navigation mesh is
//! built: what's solid inside the level's Navigation Bounds (Unreal:
//! `ANavMeshBoundsVolume`) is turned into small boxes of space, those a walker of
//! the project's size ([`ProjectNavigation`]) can stand in are kept, shrunk away
//! from walls by its radius, and turned into polygons. The building is rerecast's,
//! a Rust port of Recast (see `CREDITS.md`); the mesh and its paths are ours
//! ([`super::mesh`]).
//!
//! While playing, the mesh is built in the background once everything in the
//! level is solid ([`CollisionReady`]), again when another level opens or its
//! Navigation Bounds change. A level without Navigation Bounds has none: moves
//! there go straight, as before.

use std::sync::Arc;

use avian3d::{
    parry::{
        math::Isometry,
        shape::{Shape, TypedShape},
    },
    prelude::{Collider, ColliderAabb, ColliderDisabled, CollisionLayers, LayerMask, Sensor},
};
use bevy::{
    math::Affine3A,
    prelude::*,
    tasks::{block_on, poll_once, AsyncComputeTaskPool, Task},
};
use rerecast::{AreaType, ConfigBuilder, DetailNavmesh, HeightfieldBuilder, PolygonNavmesh, TriMesh};
use rerecast_glam as glam;
use serde::{Deserialize, Serialize};

use super::mesh::{NavMesh, PolygonParts};
use crate::{
    character::Character,
    collision::CHARACTER_LAYER,
    level::{CurrentLevel, LevelObject, ObjectKind},
    physics::{ColliderOwner, CollisionReady},
    project::ProjectSettings,
};

/// A box (an object's kind, its size turned and placed with the object) that a
/// navigation mesh is built in: characters find their way across what can be
/// walked on inside it. Several are one mesh where they meet. A level without one
/// has no mesh, and moves there go straight. Unreal: `ANavMeshBoundsVolume`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NavigationBounds {
    /// Metres along its own axes.
    pub size: [f32; 3],
}

impl Default for NavigationBounds {
    fn default() -> Self {
        // Round a room, from its floor to above a person's head.
        Self { size: [10.0, 4.0, 10.0] }
    }
}

impl NavigationBounds {
    /// From the box 1 across around the middle to the box this is where `at` puts it.
    fn affine(&self, at: &GlobalTransform) -> Affine3A {
        at.affine() * Affine3A::from_scale(Vec3::from(self.size).abs().max(Vec3::splat(0.01)))
    }
}

/// The project's navigation settings (`project.ron`'s `navigation`): the size of the
/// walker the navigation mesh is made for, the same for every character, as a
/// character's own by default. Unreal: Project Settings > Navigation Mesh's Agent
/// Radius, Agent Height, Agent Max Step Height and Agent Max Slope.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectNavigation {
    /// Metres from its middle to its side: the mesh keeps this far from walls.
    pub walker_radius: f32,
    /// Metres: it goes only where there's this much room above the floor.
    pub walker_height: f32,
    /// Metres: the tallest step it walks up (and down).
    pub step_height: f32,
    /// Degrees: the steepest floor it walks on.
    pub max_slope_degrees: f32,
    /// Play builds each level's mesh itself as it starts, never starting with the
    /// one kept beside the level (`nav::saved`): for games whose classes move solid
    /// things in Begin Play. Unreal: Runtime Generation Dynamic, roughly.
    pub rebuild_at_play: bool,
}

impl Default for ProjectNavigation {
    fn default() -> Self {
        let character = Character::default();
        Self {
            walker_radius: character.radius,
            walker_height: character.height,
            step_height: character.step_height,
            max_slope_degrees: character.max_slope_degrees,
            rebuild_at_play: false,
        }
    }
}

impl ProjectNavigation {
    /// Whether it's the size it is by default (a character's).
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// Within what a mesh can be built for: a walker at least 5 cm across and 10 cm
    /// high, steps no taller than it, slopes up to 85 degrees.
    pub fn clamped(&self) -> Self {
        let number = |v: f32, normal: f32| if v.is_finite() { v } else { normal };
        let normal = Self::default();
        let walker_radius = number(self.walker_radius, normal.walker_radius).clamp(0.05, 10.0);
        let walker_height = number(self.walker_height, normal.walker_height).clamp(0.1, 20.0);
        Self {
            walker_radius,
            walker_height,
            step_height: number(self.step_height, normal.step_height).clamp(0.0, walker_height),
            max_slope_degrees: number(self.max_slope_degrees, normal.max_slope_degrees).clamp(0.0, 85.0),
            rebuild_at_play: self.rebuild_at_play,
        }
    }

    /// Whether a mesh for one is a mesh for the other: the same walker (Rebuild At
    /// Play aside).
    pub fn same_walker(&self, other: &Self) -> bool {
        let numbers = |w: &Self| [w.walker_radius, w.walker_height, w.step_height, w.max_slope_degrees];
        numbers(self) == numbers(other)
    }
}

/// The most boxes of space a mesh is built of along either side: bigger bounds
/// are built of bigger boxes.
const MOST_CELLS: f32 = 2000.0;

/// What a mesh is built from, gathered from the level as it is.
#[derive(Clone, Debug, Default)]
pub(crate) struct BuildInput {
    /// Each Navigation Bounds: from the box 1 across round the middle to it.
    pub bounds: Vec<Affine3A>,
    /// What's solid, three corners each, where it is in the world.
    pub triangles: Vec<[Vec3; 3]>,
    pub walker: ProjectNavigation,
    /// While editing, the fingerprint of the level's objects it was gathered from
    /// (to keep the mesh beside the level, `nav::saved`).
    pub objects: Option<u64>,
}

/// The version of how a mesh is built from its inputs, part of their fingerprint
/// ([`BuildInput::fingerprint`]), so a mesh built by another version isn't up to date.
/// **Raise it whenever what's built changes**: `recast_of`, `mesh_of`, `MOST_CELLS`,
/// the Recast settings, `in_bounds`, or rerecast upgraded. Unreal: the navigation
/// mesh's data version (`NAVMESHVER_LATEST`).
pub const NAV_BUILDER_VERSION: u32 = 1;

impl BuildInput {
    /// The same number for the same bounds, solid triangles and walker, in any order,
    /// built by this [`NAV_BUILDER_VERSION`]: a mesh built from inputs of the same
    /// fingerprint is the same mesh, so it needn't be built again
    /// (`nav::build_levels`). Each triangle's and box's numbers FNV-1a hashed, the
    /// hashes added up.
    pub(crate) fn fingerprint(&self) -> u64 {
        self.fingerprint_by(NAV_BUILDER_VERSION)
    }

    /// [`Self::fingerprint`] as builder `version` would have it.
    pub(crate) fn fingerprint_by(&self, version: u32) -> u64 {
        let hash = |words: &mut dyn Iterator<Item = u32>| {
            words.fold(0xcbf2_9ce4_8422_2325_u64, |hash, word| (hash ^ u64::from(word)).wrapping_mul(0x0100_0000_01b3))
        };
        let triangles = self.triangles.iter().fold(0_u64, |sum, t| sum.wrapping_add(hash(&mut t.iter().flat_map(|c| c.to_array().map(f32::to_bits)))));
        let bounds = self.bounds.iter().fold(0_u64, |sum, b| sum.wrapping_add(hash(&mut b.to_cols_array().map(f32::to_bits).into_iter())));
        let w = &self.walker;
        let walker = hash(&mut [w.walker_radius, w.walker_height, w.step_height, w.max_slope_degrees].map(f32::to_bits).into_iter());
        let counts = [self.triangles.len() as u64, self.bounds.len() as u64];
        let numbers = [triangles, bounds, walker, counts[0], counts[1]].into_iter().flat_map(|n| [(n >> 32) as u32, n as u32]);
        hash(&mut std::iter::once(version).chain(numbers))
    }
}

/// Where a level's navigation mesh is (Unreal: the `UNavigationSystemV1`'s
/// navigation data): while playing, and while editing if the editor asks for it
/// ([`super::UpdateNavigationWhileEditing`]).
#[derive(Resource, Default)]
pub struct Navigation {
    pub(super) state: NavState,
    /// The level ([`CurrentLevel::generation`]) it's for.
    pub(super) level: u32,
    /// The walker it's for (while editing: built again when that changes).
    pub(super) walker: ProjectNavigation,
    /// While editing: when the level last changed in a way that changes the mesh
    /// (seconds of real time), if it hasn't been built again since.
    pub(super) edited_at: Option<f64>,
    /// The last mesh built, kept to be shown while the next one is built (of
    /// this level only).
    pub(super) last: Option<Arc<NavMesh>>,
    /// The Navigation Bounds objects it was last looked for in (to notice one removed).
    pub(super) bounds: Vec<Entity>,
    /// [`BuildInput::objects`] of the mesh being built, and of the one built.
    pub(super) building_from: Option<u64>,
    pub(super) built_from: Option<u64>,
    /// While editing, [`BuildInput::fingerprint`] of what the mesh built was built
    /// from (kept with it beside the level).
    pub(super) built_inputs: Option<u64>,
    /// The mesh kept beside the level and its file (read as it opened, or as the
    /// editor last wrote it), and the level ([`CurrentLevel::generation`]) it was
    /// looked for as.
    pub(super) saved: Option<(std::path::PathBuf, super::saved::SavedMesh)>,
    pub(super) read_for: Option<u32>,
    /// The level's file and the fingerprint of its objects as they are in it (as
    /// it opened or was last saved; [`CurrentLevel::saves`] seen): only a mesh of
    /// those is kept beside it.
    pub(super) level_file: Option<(std::path::PathBuf, u64)>,
    pub(super) saves_seen: u32,
    /// The fingerprint of the level's objects as play started (or the level
    /// opened while playing); none once its Navigation Bounds changed.
    pub(super) at_start: Option<u64>,
}

#[derive(Default)]
pub(super) enum NavState {
    /// Not looked yet whether the level has Navigation Bounds.
    #[default]
    Unknown,
    /// It has none: moves go straight.
    Unbounded,
    /// It has some; waiting for everything in it to be solid.
    Waiting,
    /// The mesh, and while editing its inputs' fingerprint.
    Building(Task<(NavMesh, Option<u64>)>),
    Built(Arc<NavMesh>),
}

impl Navigation {
    /// The mesh, once built.
    pub(crate) fn mesh(&self) -> Option<Arc<NavMesh>> {
        match &self.state {
            NavState::Built(mesh) => Some(mesh.clone()),
            _ => None,
        }
    }

    /// Whether the level has Navigation Bounds whose mesh isn't built yet.
    pub(crate) fn is_building(&self) -> bool {
        matches!(self.state, NavState::Waiting | NavState::Building(_))
    }

    /// Whether the level has no Navigation Bounds (moves go straight).
    pub(crate) fn is_unbounded(&self) -> bool {
        matches!(self.state, NavState::Unbounded)
    }

    /// The mesh to show (the editor's Show > Navigation): the one built, or while
    /// it's built again, the one before; none if the level has no Navigation Bounds.
    /// For tools; game code asks with `nav.find_path` and the like. Unreal: the
    /// navigation data's debug drawing (`ARecastNavMesh`'s rendering component).
    pub fn shown(&self) -> Option<Arc<NavMesh>> {
        match &self.state {
            NavState::Built(mesh) => Some(mesh.clone()),
            NavState::Unbounded => None,
            _ => self.last.clone(),
        }
    }

    /// The file of the mesh kept beside the level, as it was read or last written
    /// (`nav::saved`), if it's there: for a tool to take along with a copy of the
    /// level (the editor's Standalone Game). Unreal: the level's built data.
    pub fn kept_file(&self) -> Option<&std::path::Path> {
        self.saved.as_ref().map(|(file, _)| file.as_path()).filter(|file| file.is_file())
    }

    /// Takes a finished build, if it has finished.
    pub(super) fn poll(&mut self) {
        if let NavState::Building(task) = &mut self.state {
            if let Some((mesh, inputs)) = block_on(poll_once(task)) {
                if mesh.is_empty() {
                    warn!("The level's Navigation Bounds have nothing in them to walk on: characters can't find a way there");
                }
                let mesh = Arc::new(mesh);
                self.last = Some(mesh.clone());
                self.state = NavState::Built(mesh);
                self.built_from = self.building_from.take();
                self.built_inputs = inputs;
            }
        }
    }

    /// Builds the mesh from `input` in the background.
    pub(super) fn start(&mut self, input: BuildInput) {
        self.walker = input.walker.clone();
        self.building_from = input.objects;
        self.state = NavState::Building(AsyncComputeTaskPool::get().spawn(async move {
            let started = std::time::Instant::now();
            // (Only a mesh kept beside the level needs it.)
            let inputs = input.objects.map(|_| input.fingerprint());
            let mesh = build_mesh(&input);
            crate::frame_timing::add_part(crate::frame_timing::PartKind::Job, "Navigation mesh", started.elapsed());
            info!(
                "Navigation mesh built: {} polygons from {} triangles in {:.0} ms",
                mesh.polygon_count(),
                input.triangles.len(),
                started.elapsed().as_secs_f64() * 1000.0
            );
            (mesh, inputs)
        }));
    }
}

/// Looks, the first time it's asked in a play (or a level), whether the level has
/// Navigation Bounds; then [`Navigation`] says what it has.
pub(crate) fn look_for_bounds(world: &mut World) {
    let level = world.get_resource::<CurrentLevel>().map_or(0, |level| level.generation);
    let looked = {
        let navigation = world.resource::<Navigation>();
        navigation.level == level && !matches!(navigation.state, NavState::Unknown)
    };
    if looked {
        return;
    }
    let any = !bounds_of(world).is_empty();
    let project = world.get_resource::<ProjectSettings>().map(|p| p.navigation.clamped()).unwrap_or_default();
    let path = world.get_resource::<CurrentLevel>().and_then(|level| level.path.clone());
    let mut navigation = world.resource_mut::<Navigation>();
    if navigation.level != level {
        navigation.last = None; // another level's
    }
    navigation.level = level;
    let saved = any.then(|| super::saved::usable(&navigation, path.as_deref(), &project, project.rebuild_at_play)).flatten();
    navigation.state = match (any, saved) {
        (false, _) => NavState::Unbounded,
        (true, Some(mesh)) => {
            info!("Navigation mesh read from beside the level: {} polygons", mesh.polygon_count());
            navigation.last = Some(mesh.clone());
            navigation.walker = project;
            NavState::Built(mesh)
        }
        (true, None) => NavState::Waiting,
    };
}

/// Each frame of play: starts the level's mesh building once all of it is solid,
/// and takes it when it's built.
pub(crate) fn build_navigation(world: &mut World) {
    look_for_bounds(world);
    let ready = world.resource::<CollisionReady>().is_ready();
    let waiting = matches!(world.resource::<Navigation>().state, NavState::Waiting);
    if waiting && ready {
        let input = gather(world);
        world.resource_mut::<Navigation>().start(input);
    }
    world.resource_mut::<Navigation>().poll();
}

/// Forgets the mesh as play stops (not the one kept beside the level).
pub(crate) fn forget_navigation(mut navigation: ResMut<Navigation>) {
    let (saved, read_for, level_file, saves_seen) = (navigation.saved.take(), navigation.read_for, navigation.level_file.take(), navigation.saves_seen);
    *navigation = Navigation { saved, read_for, level_file, saves_seen, ..default() };
}

/// The level's Navigation Bounds (and remembers which objects they are).
pub(super) fn bounds_of(world: &mut World) -> Vec<Affine3A> {
    let mut objects = world.query::<(Entity, &LevelObject, &GlobalTransform)>();
    let (entities, boxes): (Vec<Entity>, Vec<Affine3A>) = objects
        .iter(world)
        .filter_map(|(entity, object, at)| match &object.0 {
            ObjectKind::NavigationBounds(bounds) => Some((entity, bounds.affine(at))),
            _ => None,
        })
        .unzip();
    if let Some(mut navigation) = world.get_resource_mut::<Navigation>() {
        navigation.bounds = entities;
    }
    boxes
}

/// What the mesh is built from: the bounds, and what in them blocks characters
/// (not volumes, not characters themselves, not what doesn't affect navigation:
/// [`super::AffectsNoNavigation`]), as it is now.
pub(crate) fn gather(world: &mut World) -> BuildInput {
    let bounds = bounds_of(world);
    let walker = world.get_resource::<ProjectSettings>().map(|p| p.navigation.clamped()).unwrap_or_default();
    let (min, max) = box_round(&bounds, &walker);
    let mut characters = world.query_filtered::<(), With<Character>>();
    let mut colliders = world.query_filtered::<(Entity, &Collider, &GlobalTransform, Option<&CollisionLayers>, Option<&ColliderAabb>, Option<&ColliderOwner>), (Without<Sensor>, Without<ColliderDisabled>)>();
    let world = &*world;
    let mut is_character = |e: Entity| characters.get(world, e).is_ok();
    let off = |e: Entity| world.entity(e).contains::<super::AffectsNoNavigation>();
    let mut triangles = Vec::new();
    for (e, collider, at, layers, aabb, owner) in colliders.iter(world) {
        // A character's own capsule is no obstacle (Unreal's pawns don't affect
        // navigation), nor what's set not to affect it.
        if is_character(e) || owner.is_some_and(|owner| is_character(owner.0)) {
            continue;
        }
        let left_out = |e: Entity| super::left_out(e, off, |e| world.get::<ChildOf>(e).map(ChildOf::parent));
        if left_out(e) || owner.is_some_and(|owner| left_out(owner.0)) {
            continue;
        }
        if let Some(layers) = layers {
            let blocks_characters = (layers.filters & CHARACTER_LAYER) != LayerMask::NONE;
            let a_character = (layers.memberships & CHARACTER_LAYER) != LayerMask::NONE;
            if !blocks_characters || a_character {
                continue;
            }
        }
        if aabb.is_some_and(|aabb| aabb.min.cmpgt(max).any() || aabb.max.cmplt(min).any()) {
            continue;
        }
        // The collider's shape has its scale in it already.
        let (_, turn, place) = at.to_scale_rotation_translation();
        shape_triangles(collider.shape_scaled().as_ref(), Affine3A::from_rotation_translation(turn, place), &mut triangles);
    }
    BuildInput { bounds, triangles, walker, objects: None }
}

/// The corners of `shape`'s surface, three by three, placed by `at`. Not what has
/// no surface to stand on (half spaces, lines).
fn shape_triangles(shape: &dyn Shape, at: Affine3A, out: &mut Vec<[Vec3; 3]>) {
    let mut add = |corners: Vec<avian3d::parry::math::Point<f32>>, indices: &[[u32; 3]]| {
        let corners: Vec<Vec3> = corners.into_iter().map(|c| at.transform_point3(Vec3::from(c))).collect();
        out.extend(indices.iter().filter_map(|[a, b, c]| Some([*corners.get(*a as usize)?, *corners.get(*b as usize)?, *corners.get(*c as usize)?])));
    };
    // As many sides round as `physics::shapes` shows round ones with.
    match shape.as_typed_shape() {
        TypedShape::Cuboid(s) => {
            let (c, i) = s.to_trimesh();
            add(c, &i);
        }
        TypedShape::RoundCuboid(s) => {
            let (c, i) = s.inner_shape.to_trimesh();
            add(c, &i);
        }
        TypedShape::Ball(s) => {
            let (c, i) = s.to_trimesh(16, 8);
            add(c, &i);
        }
        TypedShape::Capsule(s) => {
            let (c, i) = s.to_trimesh(16, 4);
            add(c, &i);
        }
        TypedShape::Cylinder(s) => {
            let (c, i) = s.to_trimesh(16);
            add(c, &i);
        }
        TypedShape::RoundCylinder(s) => {
            let (c, i) = s.inner_shape.to_trimesh(16);
            add(c, &i);
        }
        TypedShape::Cone(s) => {
            let (c, i) = s.to_trimesh(16);
            add(c, &i);
        }
        TypedShape::RoundCone(s) => {
            let (c, i) = s.inner_shape.to_trimesh(16);
            add(c, &i);
        }
        TypedShape::ConvexPolyhedron(s) => {
            let (c, i) = s.to_trimesh();
            add(c, &i);
        }
        TypedShape::RoundConvexPolyhedron(s) => {
            let (c, i) = s.inner_shape.to_trimesh();
            add(c, &i);
        }
        TypedShape::TriMesh(s) => add(s.vertices().to_vec(), s.indices()),
        TypedShape::HeightField(s) => {
            let (c, i) = s.to_trimesh();
            add(c, &i);
        }
        TypedShape::Triangle(s) => add(vec![s.a, s.b, s.c], &[[0, 1, 2]]),
        TypedShape::Compound(s) => {
            for (part_at, part) in s.shapes() {
                shape_triangles(part.as_ref(), at * affine_of(part_at), out);
            }
        }
        _ => {}
    }
}

fn affine_of(at: &Isometry<f32>) -> Affine3A {
    let (t, r) = (at.translation.vector, at.rotation);
    Affine3A::from_rotation_translation(Quat::from_xyzw(r.i, r.j, r.k, r.w), Vec3::new(t.x, t.y, t.z))
}

/// The box round all the bounds, with room round it for walls just outside them
/// to keep the mesh away, and for a floor at their very bottom.
pub(super) fn box_round(bounds: &[Affine3A], walker: &ProjectNavigation) -> (Vec3, Vec3) {
    let corners = bounds.iter().flat_map(|b| (0..8).map(move |i| b.transform_point3(Vec3::new([-0.5, 0.5][i & 1], [-0.5, 0.5][(i >> 1) & 1], [-0.5, 0.5][(i >> 2) & 1]))));
    let (min, max) = corners.fold((Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY)), |(min, max), c| (min.min(c), max.max(c)));
    let room = Vec3::new(walker.walker_radius * 2.0, walker.step_height + 0.1, walker.walker_radius * 2.0);
    (min - room, max + room)
}

/// Whether `point` is in one of the bounds, or is a floor at most `below` under one.
fn in_bounds(bounds: &[Affine3A], point: Vec3, below: f32) -> bool {
    let inside = |b: &Affine3A, p: Vec3| b.inverse().transform_point3(p).abs().cmple(Vec3::splat(0.5 + 1e-4)).all();
    bounds.iter().any(|b| inside(b, point) || inside(b, point + Vec3::Y * below))
}

/// Builds the mesh (in the background: it takes a while). Empty if there are no
/// bounds or nothing in them can be walked on; what goes wrong is said in the log.
pub(crate) fn build_mesh(input: &BuildInput) -> NavMesh {
    match build_or_why(input) {
        Ok(mesh) => mesh,
        Err(why) => {
            warn!("Couldn't build the level's navigation mesh: {why}");
            NavMesh::default()
        }
    }
}

/// The mesh, or why it couldn't be built: an error, or a panic in the builder
/// (caught here, so a level it can't cope with doesn't take the game down with it).
fn build_or_why(input: &BuildInput) -> Result<NavMesh, String> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| try_build(input))).unwrap_or_else(|panic| {
        let what = panic
            .downcast_ref::<&str>()
            .map(|s| s.to_string())
            .or_else(|| panic.downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "no reason given".into());
        Err(format!("the builder stopped ({what})"))
    })
}

#[cfg(test)]
thread_local! {
    /// Tests: makes the next build on this thread panic, as the builder might.
    static PANIC_NEXT_BUILD: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn try_build(input: &BuildInput) -> Result<NavMesh, String> {
    #[cfg(test)]
    if PANIC_NEXT_BUILD.with(|p| p.replace(false)) {
        panic!("a build made to panic");
    }
    Ok(recast_of(input)?.map_or_else(NavMesh::default, |(polygons, detail)| mesh_of(&polygons, &detail)))
}

/// Recast's steps: its polygons and their detail triangles (none without bounds).
fn recast_of(input: &BuildInput) -> Result<Option<(PolygonNavmesh, DetailNavmesh)>, String> {
    if input.bounds.is_empty() {
        return Ok(None);
    }
    let walker = input.walker.clamped();
    let (min, max) = box_round(&input.bounds, &walker);
    if !(min.is_finite() && max.is_finite()) {
        return Err("its Navigation Bounds aren't anywhere".into());
    }
    let v3 = |v: Vec3| glam::Vec3::new(v.x, v.y, v.z);
    let aabb = rerecast::Aabb3d { min: v3(min), max: v3(max) };

    // Recast's own: cells a third of the walker across, a quarter of it high (here
    // with bigger cells for very big bounds).
    let widest = (max.x - min.x).max(max.z - min.z);
    let cell_size = (walker.walker_radius / 3.0).max(widest / MOST_CELLS);
    let config = ConfigBuilder {
        cell_size_fraction: walker.walker_radius / cell_size,
        cell_height_fraction: 4.0,
        agent_radius: walker.walker_radius,
        agent_height: walker.walker_height,
        walkable_climb: walker.step_height,
        walkable_slope_angle: walker.max_slope_degrees.to_radians(),
        aabb,
        ..default()
    }
    .build();

    let mut trimesh = TriMesh::default();
    for triangle in &input.triangles {
        let (low, high) = (triangle[0].min(triangle[1]).min(triangle[2]), triangle[0].max(triangle[1]).max(triangle[2]));
        if !triangle.iter().all(|c| c.is_finite()) || low.cmpgt(max).any() || high.cmplt(min).any() {
            continue;
        }
        let first = trimesh.vertices.len() as u32;
        trimesh.vertices.extend(triangle.iter().map(|c| glam::Vec3A::new(c.x, c.y, c.z)));
        trimesh.indices.push(glam::UVec3::new(first, first + 1, first + 2));
        trimesh.area_types.push(AreaType::NOT_WALKABLE);
    }
    trimesh.mark_walkable_triangles(config.walkable_slope_angle);

    let mut heightfield = HeightfieldBuilder { aabb, cell_size: config.cell_size, cell_height: config.cell_height }
        .build()
        .map_err(|e| e.to_string())?;
    heightfield.rasterize_triangles(&trimesh, config.walkable_climb).map_err(|e| e.to_string())?;
    heightfield.filter_low_hanging_walkable_obstacles(config.walkable_climb);
    heightfield.filter_ledge_spans(config.walkable_height, config.walkable_climb);
    heightfield.filter_walkable_low_height_spans(config.walkable_height);
    let mut field = heightfield.into_compact(config.walkable_height, config.walkable_climb).map_err(|e| e.to_string())?;
    field.erode_walkable_area(config.walkable_radius);

    // Only inside the bounds (walls just outside them have kept it away already).
    for z in 0..field.height {
        for x in 0..field.width {
            for i in field.cell_at(x, z).index_range() {
                let floor = Vec3::new(
                    min.x + (x as f32 + 0.5) * config.cell_size,
                    min.y + field.spans[i].y as f32 * config.cell_height,
                    min.z + (z as f32 + 0.5) * config.cell_size,
                );
                if !in_bounds(&input.bounds, floor, walker.step_height.max(config.cell_height * 2.0)) {
                    field.areas[i] = AreaType::NOT_WALKABLE;
                }
            }
        }
    }

    field.build_distance_field();
    // A single mesh, not tiles: no border kept round it.
    field.build_regions(0, config.min_region_area, config.merge_region_area).map_err(|e| e.to_string())?;
    let contours = field.build_contours(config.max_simplification_error, config.max_edge_len, config.contour_flags);
    let polygons = contours.into_polygon_mesh(config.max_vertices_per_polygon).map_err(|e| e.to_string())?;
    let detail = DetailNavmesh::new(&polygons, &field, config.detail_sample_dist, config.detail_sample_max_error).map_err(|e| e.to_string())?;
    Ok(Some((polygons, detail)))
}

/// Recast's polygons and their detail triangles as our mesh, in the world. A
/// polygon whose numbers point outside what was built is left empty (so it
/// counts as nothing), not read past.
fn mesh_of(polygons: &PolygonNavmesh, detail: &DetailNavmesh) -> NavMesh {
    let parts = (0..polygons.polygon_count())
        .map(|p| {
            polygon_of(polygons, detail, p).unwrap_or(PolygonParts { corners: Vec::new(), next_to: Vec::new(), triangles: Vec::new() })
        })
        .collect();
    NavMesh::new(parts)
}

/// Polygon `p` of Recast's mesh, if all its numbers point at something.
fn polygon_of(polygons: &PolygonNavmesh, detail: &DetailNavmesh, p: usize) -> Option<PolygonParts> {
    let per = polygons.max_vertices_per_polygon as usize;
    let origin = polygons.aabb.min;
    let corner = |i: u16| {
        polygons.vertices.get(i as usize).map(|v| {
            Vec3::new(
                origin.x + v.x as f32 * polygons.cell_size,
                origin.y + v.y as f32 * polygons.cell_height,
                origin.z + v.z as f32 * polygons.cell_size,
            )
        })
    };
    let indices = polygons.polygons.get(p * per..(p + 1) * per)?;
    let count = indices.iter().take_while(|i| **i != PolygonNavmesh::NO_INDEX).count();
    let corners = indices[..count].iter().map(|i| corner(*i)).collect::<Option<Vec<_>>>()?;
    // Recast marks sides that go to another tile with its top bit: there are none in one mesh.
    let next_to = polygons
        .polygon_neighbors
        .get(p * per..p * per + count)?
        .iter()
        .map(|n| (*n != PolygonNavmesh::NO_CONNECTION && n & 0x8000 == 0).then_some(*n as u32))
        .collect();
    // Its detail triangles; none (a fan of its corners) if they don't fit.
    let triangles = detail
        .meshes
        .get(p)
        .and_then(|sub| {
            let (vertex, triangle) = (sub.base_vertex_index as usize, sub.base_triangle_index as usize);
            let corners = detail.vertices.get(vertex..vertex.checked_add(sub.vertex_count as usize)?)?;
            let at = |i: u8| corners.get(i as usize).map(|c| Vec3::new(c.x, c.y, c.z));
            let triangles = detail.triangles.get(triangle..triangle.checked_add(sub.triangle_count as usize)?)?;
            Some(triangles.iter().filter_map(|[a, b, c]| Some([at(*a)?, at(*b)?, at(*c)?])).collect())
        })
        .unwrap_or_default();
    Some(PolygonParts { corners, next_to, triangles })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 10 m floor at height 0, as two triangles facing up.
    fn floor(half: f32) -> Vec<[Vec3; 3]> {
        let (a, b, c, d) = (Vec3::new(-half, 0.0, -half), Vec3::new(-half, 0.0, half), Vec3::new(half, 0.0, half), Vec3::new(half, 0.0, -half));
        vec![[a, b, c], [a, c, d]]
    }

    /// A box's sides from `min` to `max`.
    fn block(min: Vec3, max: Vec3) -> Vec<[Vec3; 3]> {
        let (c, i) = avian3d::parry::shape::Cuboid::new(((max - min) * 0.5).into()).to_trimesh();
        let middle = (min + max) * 0.5;
        i.iter().map(|t| t.map(|k| Vec3::from(c[k as usize]) + middle)).collect()
    }

    fn input(triangles: Vec<[Vec3; 3]>) -> BuildInput {
        let bounds = vec![Affine3A::from_scale_rotation_translation(Vec3::new(10.0, 4.0, 10.0), Quat::IDENTITY, Vec3::new(0.0, 2.0, 0.0))];
        BuildInput { bounds, triangles, walker: ProjectNavigation::default(), objects: None }
    }

    #[test]
    fn a_builder_that_panics_gives_an_empty_mesh_and_says_why() {
        PANIC_NEXT_BUILD.with(|p| p.set(true));
        let why = build_or_why(&input(floor(20.0))).err().expect("not built");
        assert!(why.contains("a build made to panic"), "{why}");
        // As play has it: an empty mesh (and that warning in the log), not a crash.
        PANIC_NEXT_BUILD.with(|p| p.set(true));
        assert!(build_mesh(&input(floor(20.0))).is_empty());
        // The next one builds as ever.
        assert!(!build_mesh(&input(floor(20.0))).is_empty());
    }

    #[test]
    fn polygons_pointing_outside_what_was_built_are_left_out() {
        let (polygons, detail) = recast_of(&input(floor(20.0))).unwrap().expect("built");
        let whole = mesh_of(&polygons, &detail);
        assert!(whole.polygon_count() >= 2, "{}", whole.polygon_count());
        let walkable = |mesh: &NavMesh| mesh.outline().iter().filter(|(corners, ..)| *corners >= 3).count();

        // A corner past the vertices: that polygon is nothing, the rest are as they were.
        let mut bad = polygons.clone();
        bad.polygons[0] = bad.vertices.len() as u16;
        let mesh = mesh_of(&bad, &detail);
        assert_eq!(mesh.polygon_count(), whole.polygon_count());
        assert_eq!(walkable(&mesh), walkable(&whole) - 1);
        assert!(mesh.outline().iter().all(|(_, next_to, _)| !next_to.contains(&Some(0))), "nothing goes to it");

        // Detail triangles past the ends: its corners in a fan instead.
        let mut bad = detail.clone();
        bad.meshes[0].base_vertex_index = u32::MAX;
        bad.meshes[1].base_triangle_index = bad.triangles.len() as u32;
        bad.meshes[1].triangle_count = 3;
        let mesh = mesh_of(&polygons, &bad);
        assert_eq!(walkable(&mesh), walkable(&whole));
        assert!(mesh.outline()[0].2 > 0.0 && mesh.outline()[1].2 > 0.0);

        // Fewer polygon numbers than polygons: those past the end are nothing.
        let mut bad = polygons.clone();
        let per = bad.max_vertices_per_polygon as usize;
        bad.polygons.truncate(bad.polygons.len() - per);
        bad.polygon_neighbors.truncate(bad.polygon_neighbors.len() - per);
        let mesh = mesh_of(&bad, &detail);
        assert_eq!(walkable(&mesh), walkable(&whole) - 1);
    }

    #[test]
    fn a_floor_in_the_bounds_is_walked_on_away_from_its_edges() {
        let mesh = build_mesh(&input(floor(20.0)));
        assert!(!mesh.is_empty());
        let (_, at) = mesh.project(Vec3::new(1.0, 0.5, 1.0), Vec3::ZERO).expect("on the floor");
        assert!((at.y).abs() < 0.2 && at.xz().distance(Vec2::ONE) < 0.01, "{at}");
        // The floor goes on past the bounds; the mesh stops at them.
        assert!(mesh.project(Vec3::new(7.0, 0.0, 0.0), Vec3::new(0.5, 1.0, 0.5)).is_none());
        // A smaller floor: kept a walker's radius (0.4) from its edge.
        let mesh = build_mesh(&input(floor(3.0)));
        let (_, at) = mesh.project(Vec3::new(2.95, 0.0, 0.0), Vec3::new(1.0, 1.0, 1.0)).unwrap();
        assert!(at.x < 2.7 && at.x > 2.3, "{at}");
    }

    #[test]
    fn paths_go_round_what_is_solid() {
        // A wall across the middle from x -5 to 2, so the way from z 3 to z -3 goes round its end.
        let mut triangles = floor(20.0);
        triangles.extend(block(Vec3::new(-6.0, 0.0, -0.2), Vec3::new(2.0, 2.0, 0.2)));
        let mesh = build_mesh(&input(triangles));
        let path = mesh.find_path(Vec3::new(-2.0, 0.0, 3.0), Vec3::new(-2.0, 0.0, -3.0), Vec3::ZERO).expect("a way round");
        assert!(path.len() >= 3, "turns: {path:?}");
        assert!(path.iter().any(|p| p.x > 2.0), "round the wall's end: {path:?}");
        // Every leg keeps well off the wall (about a walker's radius, Recast's cells
        // making it a little less in places).
        for leg in path.windows(2) {
            for k in 0..=10 {
                let p = leg[0].lerp(leg[1], k as f32 / 10.0);
                let off = Vec2::new((p.x - 2.0).max(0.0), (p.z.abs() - 0.2).max(0.0)).length();
                assert!(off >= 0.3, "{off} m from the wall at {p}: {path:?}");
            }
        }
        // Not onto the wall's top, 2 m up: too high to step on, and no way up.
        assert!(mesh.project(Vec3::new(-2.0, 2.0, 0.0), Vec3::new(0.1, 0.3, 0.1)).is_none());
    }

    #[test]
    fn closed_in_is_no_way_and_steps_are_walked_up() {
        // A ring of walls round the middle: no way in from outside.
        let mut triangles = floor(20.0);
        for (min, max) in [((-2.0, -2.0), (2.0, -1.8)), ((-2.0, 1.8), (2.0, 2.0)), ((-2.0, -2.0), (-1.8, 2.0)), ((1.8, -2.0), (2.0, 2.0))] {
            triangles.extend(block(Vec3::new(min.0, 0.0, min.1), Vec3::new(max.0, 2.0, max.1)));
        }
        // And a step 0.3 high (under the walker's 0.35) at x 3..5.
        triangles.extend(block(Vec3::new(3.0, 0.0, -4.0), Vec3::new(5.0, 0.3, 4.0)));
        let mesh = build_mesh(&input(triangles));
        assert!(mesh.project(Vec3::ZERO, Vec3::ZERO).is_some(), "inside the ring");
        assert!(mesh.find_path(Vec3::new(-4.0, 0.0, 0.0), Vec3::ZERO, Vec3::ZERO).is_none(), "no way in");
        let up = mesh.find_path(Vec3::new(-4.0, 0.0, 3.0), Vec3::new(4.0, 0.3, 0.0), Vec3::ZERO).expect("up the step");
        // The mesh lies a little above what it's on (a box of space high), both alike.
        assert!((up.last().unwrap().y - up[0].y - 0.3).abs() < 0.1, "{up:?}");
    }

    #[test]
    fn no_bounds_or_nothing_to_stand_on_is_an_empty_mesh() {
        let none = BuildInput { triangles: floor(5.0), ..default() };
        assert!(build_mesh(&none).is_empty());
        assert!(build_mesh(&input(Vec::new())).is_empty());
        // Walls only (facing sideways): nothing to stand on.
        assert!(build_mesh(&input(block(Vec3::new(-1.0, 0.0, -1.0), Vec3::new(1.0, 0.5, 1.0)).into_iter().filter(|t| (t[1] - t[0]).cross(t[2] - t[0]).y.abs() < 1e-4).collect())).is_empty());
        // Silly sizes are kept to what can be built.
        let silly = ProjectNavigation { walker_radius: 0.0, walker_height: f32::NAN, step_height: 50.0, max_slope_degrees: 120.0, rebuild_at_play: false }.clamped();
        assert_eq!((silly.walker_radius, silly.walker_height, silly.step_height, silly.max_slope_degrees), (0.05, 1.8, 1.8, 85.0));
        let mut floor_input = input(floor(5.0));
        floor_input.walker = silly;
        assert!(!build_mesh(&floor_input).is_empty());
    }

    #[test]
    fn turned_bounds_keep_to_their_box() {
        // 4 m by 10 m, turned a quarter round: 10 m along x, 4 m along z.
        let mut input = input(floor(20.0));
        input.bounds = vec![Affine3A::from_scale_rotation_translation(Vec3::new(4.0, 4.0, 10.0), Quat::from_rotation_y(std::f32::consts::FRAC_PI_2), Vec3::new(0.0, 2.0, 0.0))];
        let mesh = build_mesh(&input);
        let extent = Vec3::new(0.2, 1.0, 0.2);
        assert!(mesh.project(Vec3::new(4.0, 0.0, 0.0), extent).is_some());
        assert!(mesh.project(Vec3::new(0.0, 0.0, 4.0), extent).is_none());
    }
}
