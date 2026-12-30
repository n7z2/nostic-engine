//! A model looked at on its own in a tool, as the editor's Model tab does (Unreal's
//! Static Mesh Editor and Skeleton Editor): the same small scene as a widget's model
//! ([`super`]), drawn into a picture the tool shows ([`LookedAt::picture`]), and only
//! when something seen in it changed. Here the model stays as it is and the camera goes
//! around it ([`ModelLook`]), and what isn't drawn in a game is drawn with it: the
//! floor's grid, what's solid, its bounds, its triangles, bones and points. It stands
//! still, or as one of its clips has it ([`ModelLook::clip`]) or animation states play it
//! ([`ModelLook::states`]), and all that goes with it.
//!
//! A place in it is a place from the model's root, as in a level.

use std::{collections::HashMap, path::Path, sync::Arc};

use bevy::{
    gltf::GltfMaterialName,
    math::Affine3A,
    pbr::wireframe::{Wireframe, WireframeColor},
    render::{
        camera::CameraProjection,
        mesh::{skinning::{SkinnedMesh, SkinnedMeshInverseBindposes}, VertexAttributeValues},
    },
};

use super::*;
use crate::{
    actor::{parts_of_model, PointPlace},
    anim::{
        clips_in,
        states::{play_look, LookPlay, StatesLook},
        ClipFacts, ClipPlay,
    },
    import::{files_of_gltf, reimport::Reimports, ModelCollision},
    models::text_of_model,
    level::Shape,
    physics::{own_parts, simple_triangles, triangles_of, CollisionPart},
    particles::{particles_out, LookParticles, ParticleSource, ParticlesLook},
    render::lighting::LightingMethod,
};

/// Degrees the picture sees from its bottom to its top.
const LENS: f32 = 40.0;
/// The nearest and furthest the camera can be from what it looks at, in metres.
const DISTANCES: [f32; 2] = [0.01, 10_000.0];

/// How a tool looks at the model of the [`ModelView`] on the same entity, and what it
/// shows besides it.
#[derive(Component, Clone, Debug, PartialEq)]
#[require(LookedAt)]
pub struct ModelLook {
    /// The picture's size in pixels; 0 while nobody sees it, and nothing is drawn.
    pub size: UVec2,
    /// Degrees the camera is around it to the right and above it.
    pub around: f32,
    pub above: f32,
    /// What it looks at, and how far that is.
    pub target: Vec3,
    pub distance: f32,
    pub background: Color,
    /// The colour of what's chosen.
    pub accent: Color,
    /// The floor: its lines are [`ModelFacts::grid_step`] apart.
    pub grid: bool,
    /// What it's solid as, if that's shown.
    pub solid: Option<ModelCollision>,
    pub bounds: bool,
    pub triangles: bool,
    pub bones: bool,
    /// The clip it's in, played, stopped or stepped ([`ClipPlay`]); at rest for none. It
    /// goes on by itself, by real time, while it's seen.
    pub clip: Option<ClipPlay>,
    /// Animation states it plays instead of a clip ([`StatesLook`]), by real time while
    /// it's seen.
    pub states: Option<StatesLook>,
    /// The points shown, as small axes, and the chosen one of them.
    pub points: Vec<PlaceOnPart>,
    pub point: Option<usize>,
    /// The part whose triangles are shown as chosen ([`ModelPart::entity`]).
    pub part: Option<Entity>,
    /// Another model shown with it, at this place: a hat tried on a point.
    pub tried: Option<(String, PlaceOnPart)>,
    /// A shape shown in place of a model's file, where the [`ModelView`] names none: a
    /// material's preview.
    pub shape: Option<Shape>,
    /// The material files shown in its slots in place of their own, by slot, as an
    /// object's ([`crate::material::MaterialSlots`]).
    pub materials: std::collections::BTreeMap<String, String>,
    /// Lit this way whatever the picture is lit with; `None`: as the Lighting Method in use.
    pub lighting: Option<LightingMethod>,
    /// Screen effects over its picture, in this order, at full weight: a `.wgsl` file or a
    /// screen effect material ([`crate::render::screen_effect`]); a screen effect
    /// material's preview.
    pub effects: Vec<String>,
    /// A particle system played at the model's root (or alone, with no model or shape),
    /// by real time while it's seen, from its start each time it's seen again: the
    /// Particle System tab's preview ([`ParticlesLook`]).
    pub particles: Option<ParticlesLook>,
}

/// What a stage showing only a [`ModelLook::particles`] is made for.
pub(super) const PARTICLES_KEY: &str = "particles only";

/// What a stage showing `shape` is made for: a shape of another size is made anew.
pub(super) fn shape_key(shape: &Shape) -> String {
    format!("shape {shape:?}")
}

/// A place that moves with a part of the model.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlaceOnPart {
    /// A part of it, or its root ([`model_root`]).
    pub part: Entity,
    /// From there, along its axes, in metres.
    pub place: Transform,
}

impl PlaceOnPart {
    fn now(&self, world: &World, root: Entity) -> Option<Transform> {
        PointPlace::of(world, root, self.part, self.place).map(|at| at.now)
    }
}

impl Default for ModelLook {
    fn default() -> Self {
        Self {
            size: UVec2::ZERO,
            around: 30.0,
            above: 22.0,
            target: Vec3::ZERO,
            distance: 3.0,
            background: Color::srgb(0.11, 0.11, 0.12),
            accent: Color::srgb(0.9, 0.68, 0.3),
            grid: true,
            solid: None,
            bounds: false,
            triangles: false,
            bones: false,
            clip: None,
            states: None,
            points: Vec::new(),
            point: None,
            part: None,
            tried: None,
            shape: None,
            materials: default(),
            effects: Vec::new(),
            lighting: None,
            particles: None,
        }
    }
}

impl ModelLook {
    /// Where the camera is and the way it looks.
    pub fn camera(&self) -> Transform {
        let turn = Quat::from_euler(EulerRot::YXZ, self.around.to_radians(), -self.above.to_radians(), 0.0);
        Transform::from_translation(self.target + turn * Vec3::Z * self.distance).with_rotation(turn)
    }

    pub fn lens(&self) -> PerspectiveProjection {
        let size = self.size.max(UVec2::ONE).as_vec2();
        PerspectiveProjection {
            fov: LENS.to_radians(),
            aspect_ratio: size.x / size.y,
            near: self.distance * 0.01,
            far: self.distance * 1000.0,
        }
    }

    /// Turns the camera around what it looks at, dragged by `by` in shares of the
    /// picture's height: what's in front goes with the mouse.
    pub fn orbit(&mut self, by: Vec2) {
        self.around = wrapped(self.around - by.x * 180.0);
        self.above = (self.above + by.y * 180.0).clamp(-90.0, 90.0);
    }

    /// Moves it sideways, dragged by `by` in shares of the picture's height: what it
    /// looks at goes with the mouse.
    pub fn pan(&mut self, by: Vec2) {
        let height = 2.0 * (LENS / 2.0).to_radians().tan() * self.distance;
        let turn = self.camera().rotation;
        self.target += turn * Vec3::new(-by.x, by.y, 0.0) * height;
    }

    /// Goes nearer by the wheel's `lines`: a tenth of the way for each.
    pub fn zoom(&mut self, lines: f32) {
        self.distance = (self.distance * 0.9f32.powf(lines)).clamp(DISTANCES[0], DISTANCES[1]);
    }

    /// Looks at the box from `low` to `high`, all of it, from the side it looks from.
    pub fn frame(&mut self, low: Vec3, high: Vec3) {
        let size = self.size.max(UVec2::ONE).as_vec2();
        let half = (LENS / 2.0).to_radians();
        let narrow = (half.tan() * (size.x / size.y).min(1.0)).atan();
        let radius = ((high - low).length() / 2.0).max(0.01);
        self.target = (low + high) / 2.0;
        self.distance = (radius / narrow.sin()).clamp(DISTANCES[0], DISTANCES[1]);
    }

    /// What's under a place of the picture, from (0, 0) at its top left to (1, 1).
    pub fn ray(&self, at: Vec2) -> Ray3d {
        let camera = self.camera();
        let up = (LENS / 2.0).to_radians().tan();
        let size = self.size.max(UVec2::ONE).as_vec2();
        let ahead = Vec3::new((at.x * 2.0 - 1.0) * up * size.x / size.y, (1.0 - at.y * 2.0) * up, -1.0);
        Ray3d::new(camera.translation, Dir3::new(camera.rotation * ahead).unwrap_or(Dir3::NEG_Z))
    }

    /// Where a place of the model is in the picture, as in [`ModelLook::ray`]; nothing
    /// behind the camera.
    pub fn in_picture(&self, at: Vec3) -> Option<Vec2> {
        let seen = self.camera().compute_matrix().inverse() * at.extend(1.0);
        let on = self.lens().get_clip_from_view() * seen;
        (on.w > 1e-6).then(|| Vec2::new(on.x / on.w + 1.0, 1.0 - on.y / on.w) / 2.0)
    }

    /// What's drawn with the model, wherever it's seen from.
    fn helpers(&self) -> Self {
        Self { size: UVec2::ZERO, around: 0.0, above: 0.0, target: Vec3::ZERO, distance: 0.0, tried: None, clip: None, states: None, particles: None, ..self.clone() }
    }
}

/// What there is of a [`ModelLook`]'s model.
#[derive(Component, Clone, Debug, Default)]
pub struct LookedAt {
    /// The last one that was complete.
    pub picture: Option<Handle<Image>>,
    /// Once all of it is there; another one when its file was read again.
    pub facts: Option<Arc<ModelFacts>>,
    /// Its file can't be read.
    pub failed: bool,
}

/// What a model has, as it's drawn at rest, with no clip.
#[derive(Clone, Debug, Default)]
pub struct ModelFacts {
    /// The box around it, in metres from its root.
    pub low: Vec3,
    pub high: Vec3,
    pub triangles: usize,
    pub vertices: usize,
    /// Its meshes, one for each material of an object.
    pub parts: Vec<ModelPart>,
    /// What things can be attached to in its file, each before what's under it.
    pub places: Vec<ModelPlace>,
    /// Nothing for a model that's no file of the project.
    pub file: Option<FileFacts>,
}

#[derive(Clone, Debug)]
pub struct ModelPart {
    pub entity: Entity,
    /// The object's, as named in Blender.
    pub name: String,
    pub material: String,
    pub textures: Vec<PartTexture>,
    pub triangles: usize,
    pub vertices: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PartTexture {
    pub name: String,
    pub size: UVec2,
}

#[derive(Clone, Debug)]
pub struct ModelPlace {
    pub entity: Entity,
    pub name: String,
    pub bone: bool,
    /// The one it's under, by its number among [`ModelFacts::places`].
    pub on: Option<usize>,
    /// From the model's root, without a size, at rest.
    pub place: Transform,
}

/// What's read from a model's file itself.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FileFacts {
    /// With the data and textures beside a `.gltf`.
    pub bytes: u64,
    pub clips: Vec<ClipFacts>,
    /// Its textures' names, by their number in it.
    textures: Vec<String>,
}

impl ModelFacts {
    /// Metres between two lines of the floor: 1, or less for something small; half a
    /// metre where there's nothing (a particle system's picture).
    pub fn grid_step(&self) -> f32 {
        let widest = (self.high - self.low).max_element();
        if widest > 2.0 { 1.0 } else if widest > 0.2 { 0.1 } else if widest > 0.0 { 0.01 } else { 0.5 }
    }
}

impl FileFacts {
    /// Those of the file `file` on disk, as far as they can be read.
    pub fn read(file: &Path) -> Self {
        let size = |file: &Path| std::fs::metadata(file).map_or(0, |about| about.len());
        let beside = match file.extension().is_some_and(|ending| ending.eq_ignore_ascii_case("gltf")) {
            true => files_of_gltf(file).unwrap_or_default(),
            false => Vec::new(),
        };
        let bytes = size(file) + beside.iter().map(|one| size(&file.with_file_name(one))).sum::<u64>();
        let gltf = text_of_model(file).and_then(|text| serde_json::from_slice::<serde_json::Value>(&text).ok()).unwrap_or_default();
        let list = |name: &str| gltf[name].as_array().cloned().unwrap_or_default();
        let images = list("images");
        let name = |one: &serde_json::Value| one["name"].as_str().filter(|name| !name.is_empty()).map(str::to_owned);
        let image = |texture: &serde_json::Value| name(images.get(texture["source"].as_u64()? as usize)?).or_else(|| name(texture));
        Self {
            bytes,
            clips: clips_in(&gltf),
            textures: list("textures").iter().enumerate().map(|(nth, texture)| image(texture).unwrap_or(format!("Texture {nth}"))).collect(),
        }
    }
}

// ---------------------------------------------------------------------------
// What it's made of
// ---------------------------------------------------------------------------

/// The root of the model `look` looks at: a place in its scene is from there. Nothing
/// until all of it is there.
pub fn model_root(world: &World, look: Entity) -> Option<Entity> {
    let stage = world.get::<StagesOf>(look)?.0.first()?;
    world.get::<Stage>(*stage).filter(|stage| stage.ball.is_some()).map(|stage| stage.holder)
}

/// The part of the model drawn at a place of the picture ([`ModelLook::ray`]).
pub fn part_at(world: &World, look: Entity, at: Vec2) -> Option<Entity> {
    let (root, ray) = (model_root(world, look)?, world.get::<ModelLook>(look)?.ray(at));
    let hits = meshes_of(world, root).into_iter().filter_map(|part| {
        let corners = drawn_triangles(world, root, part)?;
        let nearest = corners.chunks_exact(3).filter_map(|c| hit(ray, [c[0], c[1], c[2]])).min_by(f32::total_cmp);
        Some((nearest?, part))
    });
    hits.min_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, part)| part)
}

/// How far along `ray` a triangle is, from either side.
fn hit(ray: Ray3d, [a, b, c]: [Vec3; 3]) -> Option<f32> {
    let (ab, ac, from) = (b - a, c - a, ray.origin - a);
    let across = ray.direction.cross(ac);
    let det = ab.dot(across);
    if det.abs() < 1e-12 {
        return None;
    }
    let u = from.dot(across) / det;
    let up = from.cross(ab);
    let v = ray.direction.dot(up) / det;
    let far = ac.dot(up) / det;
    (u >= 0.0 && v >= 0.0 && u + v <= 1.0 && far > 0.0).then_some(far)
}

fn meshes_of(world: &World, root: Entity) -> Vec<Entity> {
    own_parts(world, root).into_iter().filter(|part| world.get::<Mesh3d>(*part).is_some()).collect()
}

/// Where `part` is from `root`.
fn place_in(world: &World, root: Entity, part: Entity) -> Option<Affine3A> {
    let mut place = Affine3A::IDENTITY;
    let mut at = part;
    while at != root {
        place = world.get::<Transform>(at)?.compute_affine() * place;
        at = world.get::<ChildOf>(at)?.parent();
    }
    Some(place)
}

fn mesh_of(world: &World, part: Entity) -> Option<&Mesh> {
    let mesh = world.get::<Mesh3d>(part).map(|mesh| &mesh.0).or_else(|| world.get::<CollisionPart>(part).map(|part| &part.mesh))?;
    world.get_resource::<Assets<Mesh>>()?.get(mesh)
}

/// The parts of the model made to be its collision, and what each is solid as.
fn collision_parts(world: &World, root: Entity) -> Vec<(Entity, ModelCollision)> {
    own_parts(world, root).into_iter().filter_map(|part| Some((part, world.get::<CollisionPart>(part)?.shape))).collect()
}

/// The vertices of a mesh where they're drawn, from `root`: with its bones' pose.
fn drawn_vertices(world: &World, root: Entity, part: Entity) -> Option<Vec<Vec3>> {
    let mesh = mesh_of(world, part)?;
    let corners = mesh.attribute(Mesh::ATTRIBUTE_POSITION)?.as_float3()?.iter().map(|corner| Vec3::from_array(*corner));
    let Some(skin) = world.get::<SkinnedMesh>(part) else {
        let place = place_in(world, root, part)?;
        return Some(corners.map(|corner| place.transform_point3(corner)).collect());
    };
    let back = world.get_resource::<Assets<SkinnedMeshInverseBindposes>>()?.get(&skin.inverse_bindposes)?;
    let joints = skin.joints.iter().zip(back.iter()).map(|(joint, back)| Some(place_in(world, root, *joint)? * Affine3A::from_mat4(*back)));
    let joints: Vec<Affine3A> = joints.collect::<Option<_>>()?;
    let Some(VertexAttributeValues::Uint16x4(of)) = mesh.attribute(Mesh::ATTRIBUTE_JOINT_INDEX) else { return None };
    let Some(VertexAttributeValues::Float32x4(weights)) = mesh.attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT) else { return None };
    let posed = |((corner, of), weights): ((Vec3, &[u16; 4]), &[f32; 4])| {
        let moved = |(joint, weight): (&u16, &f32)| Some(joints.get(*joint as usize)?.transform_point3(corner) * *weight);
        of.iter().zip(weights).filter_map(moved).sum()
    };
    Some(corners.zip(of).zip(weights).map(posed).collect())
}

/// The corners of a mesh's triangles where they're drawn, three by three.
fn drawn_triangles(world: &World, root: Entity, part: Entity) -> Option<Vec<Vec3>> {
    let (vertices, mesh) = (drawn_vertices(world, root, part)?, mesh_of(world, part)?);
    Some(match mesh.indices() {
        Some(indices) => indices.iter().filter_map(|index| vertices.get(index).copied()).collect(),
        None => vertices,
    })
}

/// The corners, three by three, of what a part is solid as, where physics puts it
/// (`physics::build_colliders`): by its place, turn and size, without the slant a turned
/// part has under an unevenly scaled one. None for what isn't solid.
fn solid_triangles(world: &World, root: Entity, part: Entity, collision: ModelCollision) -> Vec<Vec3> {
    let Some((mesh, place)) = mesh_of(world, part).zip(place_in(world, root, part)) else { return Vec::new() };
    // Skinned meshes aren't (`physics::SolidMeshes`).
    if collision == ModelCollision::None || world.get::<SkinnedMesh>(part).is_some() {
        return Vec::new();
    }
    let place = GlobalTransform::from(place).compute_transform();
    let (corners, place) = match simple_triangles(mesh, collision, place.scale) {
        Some(corners) => (corners, place.with_scale(Vec3::ONE)), // the scale in them
        None => (triangles_of(mesh).unwrap_or_default(), place),
    };
    corners.into_iter().map(|corner| place.transform_point(corner)).collect()
}

fn facts(world: &World, root: Entity, model: &str) -> ModelFacts {
    let file = world.get_resource::<Reimports>().map(|files| files.folder().join(model)).filter(|file| file.is_file());
    let mut facts = ModelFacts { file: file.map(|file| FileFacts::read(&file)), ..default() };
    let (mut low, mut high) = (Vec3::INFINITY, Vec3::NEG_INFINITY);
    let name_of = |part: Entity| world.get::<Name>(part).map(|name| name.to_string()).unwrap_or_default();
    let mut bones: Vec<Entity> = Vec::new();
    for part in meshes_of(world, root) {
        let Some(vertices) = drawn_vertices(world, root, part) else { continue };
        for corner in &vertices {
            (low, high) = (low.min(*corner), high.max(*corner));
        }
        bones.extend(world.get::<SkinnedMesh>(part).into_iter().flat_map(|skin| &skin.joints));
        let triangles = mesh_of(world, part).and_then(|mesh| mesh.indices()).map_or(vertices.len(), |indices| indices.len()) / 3;
        (facts.triangles, facts.vertices) = (facts.triangles + triangles, facts.vertices + vertices.len());
        let object = world.get::<ChildOf>(part).map(|of| name_of(of.parent())).filter(|name| !name.is_empty());
        facts.parts.push(ModelPart {
            entity: part,
            name: object.unwrap_or_else(|| name_of(part)),
            material: world.get::<GltfMaterialName>(part).map(|name| name.0.clone()).unwrap_or_default(),
            textures: textures_of(world, part, facts.file.as_ref()),
            triangles,
            vertices: vertices.len(),
        });
    }
    let names: HashMap<Entity, &str> = parts_of_model(world, root).into_iter().collect();
    let only_bones = facts.parts.is_empty();
    let mut left: Vec<(Entity, Option<usize>)> = vec![(root, None)];
    while let Some((part, mut on)) = left.pop() {
        if let (Some(name), Some(place)) = (names.get(&part), place_in(world, root, part)) {
            let (_, rotation, translation) = place.to_scale_rotation_translation();
            let place = Transform { translation, rotation, ..default() };
            facts.places.push(ModelPlace { entity: part, name: name.to_string(), bone: only_bones || bones.contains(&part), on, place });
            on = Some(facts.places.len() - 1);
        }
        left.extend(world.get::<Children>(part).into_iter().flat_map(|children| children.iter().rev()).map(|child| (child, on)));
    }
    if !low.is_finite() {
        // Only bones, or nothing at all.
        for at in facts.places.iter().map(|place| place.place.translation) {
            (low, high) = (low.min(at), high.max(at));
        }
    }
    (facts.low, facts.high) = if low.is_finite() { (low, high) } else { default() };
    facts
}

fn textures_of(world: &World, part: Entity, file: Option<&FileFacts>) -> Vec<PartTexture> {
    let material = world.get::<MeshMaterial3d<NosMaterial>>(part).and_then(|of| world.get_resource::<Assets<NosMaterial>>()?.get(&of.0));
    let (Some(material), Some(images), Some(server)) = (material, world.get_resource::<Assets<Image>>(), world.get_resource::<AssetServer>()) else {
        return Vec::new();
    };
    let named = |id: AssetId<Image>| {
        let path = server.get_path(id)?;
        let inside = path.label().and_then(|label| file?.textures.get(label.strip_prefix("Texture")?.parse::<usize>().ok()?).cloned());
        let beside = || path.path().file_name().map(|name| name.to_string_lossy().into_owned());
        Some(PartTexture { name: inside.or_else(beside)?, size: images.get(id)?.size() })
    };
    let mut found: Vec<PartTexture> = Vec::new();
    for texture in textures(material).filter_map(named) {
        if !found.contains(&texture) {
            found.push(texture);
        }
    }
    found
}

// ---------------------------------------------------------------------------
// What's drawn with it
// ---------------------------------------------------------------------------

const GRID: Color = Color::srgba(1.0, 1.0, 1.0, 0.07);
const GRID_MIDDLE: Color = Color::srgba(1.0, 1.0, 1.0, 0.2);
const SOLID: Color = Color::srgb(0.35, 0.78, 0.5);
const BOUNDS: Color = Color::srgb(0.75, 0.75, 0.78);
const TRIANGLES: Color = Color::srgb(0.45, 0.62, 0.85);
const BONES: Color = Color::srgb(0.55, 0.8, 0.95);
const AXES: [(Vec3, Color); 3] =
    [(Vec3::X, Color::srgb(0.9, 0.35, 0.35)), (Vec3::Y, Color::srgb(0.45, 0.8, 0.4)), (Vec3::Z, Color::srgb(0.4, 0.55, 0.95))];

/// On a [`Stage`] a [`ModelLook`] is of.
#[derive(Component)]
pub(super) struct Helpers {
    /// Lines among the model's parts, and lines over all of it.
    within: Entity,
    over: Entity,
    /// What they were drawn for, and of which parts.
    drawn: Option<(ModelLook, Arc<ModelFacts>, Pose)>,
}

/// A clip and the seconds it's at; nothing at rest.
type Pose = Option<(String, f32)>;

/// How a tool has the model stand.
#[derive(Default)]
pub(super) struct Posing {
    /// Its file with its clips, once one was asked for, and them.
    file: Option<Handle<Gltf>>,
    clips: Option<AnimationLibrary>,
    /// Frames until Bevy has taken them in.
    wait: u32,
    /// What its parts are put to, and whether they're still being put there.
    now: Pose,
    putting: bool,
    /// The animation states it plays, and how many frames they've moved it.
    states: LookPlay,
    moved: u32,
}

/// What [`Posing::now`] says while animation states play: a pose of each frame they move
/// it (no clip has such a name).
const STATES_POSE: &str = "\0states";

/// Goes on with the clips of the models looked at, and has their parts put where those
/// have them: only when that changes, so one that stands still costs nothing. Before Bevy's
/// own animation, which does it, in the same frame.
#[allow(clippy::type_complexity)]
pub(super) fn pose_looks(
    mut commands: Commands,
    time: Res<Time<Real>>,
    server: Res<AssetServer>,
    (files, lengths): (Option<Res<Assets<Gltf>>>, Option<Res<Assets<AnimationClip>>>),
    graphs: Option<ResMut<Assets<AnimationGraph>>>,
    mut looks: Query<(&mut ModelLook, &LookedAt, &ModelView, &StagesOf)>,
    mut stages: Query<&mut Stage>,
    children: Query<&Children>,
    mut players: Query<(&mut AnimationPlayer, Has<OnStage>, Option<&mut AnimationGraphHandle>)>,
    mut parts: Query<(&OnStage, &mut Transform)>,
) {
    let (Some(files), Some(lengths), Some(mut graphs)) = (files, lengths, graphs) else { return };
    for (mut look, at, view, of) in &mut looks {
        let Some(mut stage) = of.0.first().and_then(|stage| stages.get_mut(*stage).ok()) else { continue };
        if stage.posing.file.is_none() && look.clip.is_none() && look.states.is_none() || look.size.min_element() == 0 {
            continue;
        }
        let holder = stage.holder;
        let playing: Vec<Entity> = children.iter_descendants(holder).filter(|part| players.contains(*part)).collect();
        // Its parts come, or come again: they're taken as they are at rest first.
        let fresh = playing.iter().any(|player| players.get(*player).is_ok_and(|(_, on_stage, _)| !on_stage));
        if at.facts.is_none() || stage.ball.is_none() || fresh {
            stage.posing = default();
            continue;
        }
        let posing = &mut stage.posing;
        let file = posing.file.get_or_insert_with(|| server.load(view.model.clone()));
        if posing.clips.is_none() {
            let Some(file) = files.get(&*file) else { continue };
            let clips = AnimationLibrary::of(file, &mut graphs);
            for player in &playing {
                commands.entity(*player).insert(AnimationGraphHandle(clips.graph.clone()));
            }
            (posing.clips, posing.wait) = (Some(clips), 3);
        }
        if posing.wait > 0 {
            posing.wait -= 1;
            continue;
        }
        let at_rest = |parts: &mut Query<(&OnStage, &mut Transform)>| {
            for part in children.iter_descendants(holder) {
                if let Ok((rest, mut at)) = parts.get_mut(part) {
                    at.set_if_neq(rest.0);
                }
            }
        };
        if let Some(mut wanted) = look.states.clone() {
            let (Some(clips), Some(&first)) = (posing.clips.as_ref(), playing.first()) else { continue };
            if !posing.states.is_playing() {
                at_rest(&mut parts); // (what its clip moved and they don't)
            }
            let Ok((mut animations, _, Some(mut graph))) = players.get_mut(first) else { continue };
            let moved = play_look(&mut posing.states, &mut wanted, clips, (first, &mut *animations, &mut *graph), &mut graphs, &lengths, time.delta_secs());
            if look.states.as_ref() != Some(&wanted) {
                look.states = Some(wanted);
            }
            if moved && !posing.states.is_playing() {
                at_rest(&mut parts); // (it has no states now)
            }
            if moved {
                posing.moved = (posing.moved + 1) % 1_000_000;
                (posing.now, posing.putting) = (Some((STATES_POSE.to_owned(), posing.moved as f32)), false);
                stage.drawn = None;
            }
            continue;
        }
        if std::mem::take(&mut posing.states).is_playing() {
            // Its clips' own graph again; put as they have it from rest, below.
            for player in &playing {
                if let Ok((mut animations, _, Some(mut graph))) = players.get_mut(*player) {
                    animations.stop_all();
                    graph.0 = posing.clips.as_ref().map(|clips| clips.graph.clone()).unwrap_or_default();
                }
            }
            posing.now = Some((STATES_POSE.to_owned(), -1.0));
        }
        // (One the file hasn't got is none.)
        let wanted: Pose = look.clip.clone().and_then(|mut play| {
            let length = lengths.get(&posing.clips.as_ref()?.clips.get(&play.clip)?.clip)?.duration();
            play.at = play.at.clamp(0.0, length);
            play.go_on(time.delta_secs(), length);
            let pose = (play.clip.clone(), play.at);
            if look.clip.as_ref() != Some(&play) {
                look.clip = Some(play);
            }
            Some(pose)
        });
        if wanted == posing.now {
            if std::mem::take(&mut posing.putting) {
                for player in playing {
                    if let Ok((mut player, ..)) = players.get_mut(player) {
                        player.stop_all();
                    }
                }
            }
            continue;
        }
        let clip = |pose: &Pose| pose.as_ref().map(|(clip, _)| clip.clone());
        if clip(&wanted) != clip(&posing.now) {
            // What this one doesn't move isn't left where the other had it.
            at_rest(&mut parts);
        }
        let node = wanted.as_ref().and_then(|(clip, at)| Some((posing.clips.as_ref()?.clips.get(clip)?.node, *at)));
        for player in playing {
            let Ok((mut player, ..)) = players.get_mut(player) else { continue };
            player.stop_all();
            if let Some((node, at)) = node {
                player.start(node).seek_to(at).pause();
            }
        }
        (posing.now, posing.putting) = (wanted, true);
        // Its picture is another one.
        stage.drawn = None;
    }
}

/// Where a look's particle system plays, with what it was last told.
#[derive(Component)]
pub(super) struct PlayedInLook {
    restarts: u32,
    /// Real seconds since it started.
    time: f32,
}

/// Whether [`play_particles`] has anything to do: a look plays particles, or did.
pub(super) fn particles_to_play(looks: Query<&ModelLook>, played: Query<(), With<PlayedInLook>>) -> bool {
    !played.is_empty() || looks.iter().any(|look| look.particles.is_some())
}

/// Plays each seen look's particle system at its model's root, on its stage's layer, so
/// only its camera draws them, facing it: from the start as it's first seen, again when
/// [`ParticlesLook::restarts`] goes up and, looping, once it's done; and says how long
/// it's played and how many are out. One no longer seen, or asked for, goes.
pub(super) fn play_particles(world: &mut World, looks: &mut QueryState<(Entity, &ModelLook, &StagesOf)>) {
    let all: Vec<(Entity, Option<ParticlesLook>, Entity)> = looks
        .iter(world)
        .filter_map(|(entity, look, of)| Some((entity, look.particles.clone().filter(|_| look.size.min_element() > 0), *of.0.first()?)))
        .collect();
    let seconds = world.get_resource::<Time<Real>>().map_or(0.0, Time::delta_secs);
    for (look, wanted, stage) in all {
        let Some((now, holder, layer)) = world.get::<Stage>(stage).map(|stage| (stage.particles, stage.holder, stage.layer)) else { continue };
        let now = now.filter(|played| world.get_entity(*played).is_ok());
        let Some(wanted) = wanted else {
            if let Some(played) = now {
                world.entity_mut(played).despawn();
            }
            if let Some(mut stage) = world.get_mut::<Stage>(stage) {
                stage.particles = None;
            }
            continue;
        };
        let played = match now {
            Some(played) => played,
            None => {
                let made = (
                    Name::new("Particles"),
                    Effect,
                    ChildOf(holder),
                    Transform::default(),
                    Visibility::default(),
                    RenderLayers::layer(layer),
                    LookParticles { system: wanted.system.clone() },
                    ParticleSource::default(),
                    PlayedInLook { restarts: wanted.restarts, time: 0.0 },
                );
                let made = world.spawn(made).id();
                if let Some(mut stage) = world.get_mut::<Stage>(stage) {
                    stage.particles = Some(made);
                }
                made
            }
        };
        let mut entity = world.entity_mut(played);
        if entity.get::<LookParticles>().is_some_and(|looked| looked.system != wanted.system) {
            entity.insert(LookParticles { system: wanted.system.clone() });
        }
        let restarted = entity.get::<PlayedInLook>().is_some_and(|at| at.restarts != wanted.restarts);
        let done = entity.get::<ParticleSource>().is_some_and(|source| source.inactive);
        if let Some(mut source) = entity.get_mut::<ParticleSource>() {
            match () {
                _ if restarted => source.activate(true),
                _ if done && wanted.looping => source.activate(false),
                _ => {}
            }
        }
        let time = match entity.get_mut::<PlayedInLook>() {
            Some(mut at) => {
                if restarted || done && wanted.looping {
                    (at.restarts, at.time) = (wanted.restarts, 0.0);
                } else if !done {
                    at.time += seconds;
                }
                at.time
            }
            None => 0.0,
        };
        let out = particles_out(world, played);
        if let Some(mut look) = world.get_mut::<ModelLook>(look) {
            if let Some(said) = look.particles.as_ref().filter(|said| said.time != time || said.out != out) {
                let said = ParticlesLook { time, out, ..said.clone() };
                look.particles = Some(said);
            }
        }
    }
}

/// Whether [`look_at_models`] has anything to do: it keeps the frame's other systems
/// waiting, so a model that's still, or that nobody sees, goes without it.
pub(super) fn looks_to_do(
    looks: Query<(&ModelLook, &LookedAt, &StagesOf)>,
    stages: Query<(&Stage, Option<&Helpers>)>,
    tried_at: Query<&TriedAt>,
) -> bool {
    looks.iter().any(|(look, at, of)| {
        let Some((stage, helpers)) = of.0.first().and_then(|stage| stages.get(*stage).ok()) else { return false };
        if stage.ball.is_none() && at.facts.is_some() {
            return true;
        }
        let tried = match (&look.tried, &stage.tried) {
            (Some((model, place)), Some((now, holder))) => model == now && tried_at.get(*holder).is_ok_and(|at| at.0 == *place && at.1 == stage.posing.now),
            (wanted, now) => wanted.is_none() && now.is_none(),
        };
        let drawn = || match (&at.facts, helpers.and_then(|helpers| helpers.drawn.as_ref())) {
            (Some(facts), Some((drawn, of, pose))) => *pose == stage.posing.now && *drawn == look.helpers() && Arc::ptr_eq(of, facts),
            _ => false,
        };
        look.size.min_element() > 0 && !(tried && (stage.ball.is_none() || drawn()))
    })
}

/// Puts the model that's tried on next to the one looked at, works out what there is of
/// that, and draws what's shown with it. One nobody sees only forgets what its file had
/// when that's read again.
pub(super) fn look_at_models(world: &mut World, looks: &mut QueryState<(Entity, &ModelLook, &ModelView, &StagesOf)>) {
    let all: Vec<Entity> = looks.iter(world).map(|(entity, ..)| entity).collect();
    for entity in all {
        let root = model_root(world, entity);
        if root.is_none() && world.get::<LookedAt>(entity).is_some_and(|at| at.facts.is_some()) {
            world.get_mut::<LookedAt>(entity).into_iter().for_each(|mut at| at.facts = None);
        }
        let Ok((_, look, view, stages)) = looks.get(world, entity) else { continue };
        let Some(stage) = stages.0.first().copied().filter(|_| look.size.min_element() > 0) else { continue };
        let (look, model) = (look.clone(), view.model.clone());
        try_model(world, stage, look.tried.as_ref());
        let Some(root) = root else { continue };
        let known = world.get::<LookedAt>(entity).and_then(|at| at.facts.clone());
        let facts = known.unwrap_or_else(|| {
            let facts = Arc::new(facts(world, root, &model));
            world.get_mut::<LookedAt>(entity).into_iter().for_each(|mut at| at.facts = Some(facts.clone()));
            facts
        });
        draw_helpers(world, stage, root, look.helpers(), facts);
    }
}

/// On a model that's tried on: where it was put, and as the other stood how.
#[derive(Component)]
pub(super) struct TriedAt(PlaceOnPart, Pose);

fn try_model(world: &mut World, stage: Entity, tried: Option<&(String, PlaceOnPart)>) {
    let Some((holder, pose)) = world.get::<Stage>(stage).map(|stage| (stage.holder, stage.posing.now.clone())) else { return };
    // (On a part that's gone, until another is said: where it was.)
    let place_of = |world: &World, tried: &PlaceOnPart| tried.now(world, holder);
    let Some(now) = world.get::<Stage>(stage).map(|stage| stage.tried.as_ref().map(|(model, holder)| (model.clone(), *holder))) else { return };
    if now.as_ref().map(|(model, _)| model) != tried.map(|(model, _)| model) {
        if let Some((_, old)) = now {
            world.entity_mut(old).despawn();
        }
        let made = tried.map(|(model, on)| {
            let place = place_of(world, on).unwrap_or_default();
            let scene: Handle<Scene> = world.resource::<AssetServer>().load(GltfAssetLabel::Scene(0).from_asset(model.clone()));
            let holder = world.spawn((Name::new("Tried On"), Effect, ChildOf(stage), place, TriedAt(*on, pose), Visibility::default(), SceneRoot(scene))).id();
            (model.clone(), holder)
        });
        if let Some(mut stage) = world.get_mut::<Stage>(stage) {
            (stage.tried, stage.drawn) = (made, None);
        }
    } else if let Some(((_, holder), (_, on))) = now.zip(tried) {
        let place = place_of(world, on);
        let mut holder = world.entity_mut(holder);
        holder.insert(TriedAt(*on, pose));
        if let Some((mut at, place)) = holder.get_mut::<Transform>().zip(place) {
            at.set_if_neq(place);
        }
    }
}

fn draw_helpers(world: &mut World, stage: Entity, root: Entity, look: ModelLook, facts: Arc<ModelFacts>) {
    let before = world.get::<Helpers>(stage).and_then(|helpers| helpers.drawn.as_ref());
    let pose = world.get::<Stage>(stage).and_then(|stage| stage.posing.now.clone());
    if before.is_some_and(|(drawn, of, at)| *drawn == look && Arc::ptr_eq(of, &facts) && *at == pose) {
        return;
    }
    let same_parts = before.is_some_and(|(_, of, _)| Arc::ptr_eq(of, &facts));
    let wires = |look: &ModelLook| (look.triangles, look.part, look.accent);
    if !(same_parts && before.is_some_and(|(drawn, ..)| wires(drawn) == wires(&look))) {
        for part in facts.parts.iter().map(|part| part.entity) {
            let Ok(mut part) = world.get_entity_mut(part) else { continue };
            let chosen = look.part == Some(part.id());
            part.remove::<(Wireframe, NoWireframe)>();
            match chosen || look.triangles {
                true => part.insert((Wireframe, WireframeColor { color: if chosen { look.accent } else { TRIANGLES } })),
                false => part.insert(NoWireframe),
            };
        }
    }
    let Some((within, over)) = lines(world, root, &look, &facts) else { return };
    let Some(layer) = world.get::<Stage>(stage).map(|stage| stage.layer) else { return };
    let [within, over] = [within, over].map(|lines| world.resource_mut::<Assets<GizmoAsset>>().add(lines));
    let there = world.get::<Helpers>(stage).map(|helpers| [helpers.within, helpers.over]);
    let mut lines_of = |nth: usize, handle: Handle<GizmoAsset>, width: f32, depth_bias: f32| {
        let gizmo = Gizmo { handle, line_config: GizmoLineConfig { width, ..default() }, depth_bias };
        match there {
            Some(there) => world.entity_mut(there[nth]).insert(gizmo).id(),
            None => world.spawn((Name::new("Lines"), Effect, ChildOf(stage), Visibility::default(), RenderLayers::layer(layer), gizmo)).id(),
        }
    };
    let within = lines_of(0, within, 1.5, -0.0005);
    let over = lines_of(1, over, 2.0, -1.0);
    world.entity_mut(stage).insert(Helpers { within, over, drawn: Some((look, facts, pose)) });
}

/// The lines among the model's parts and those over them; nothing where none can be
/// drawn (an app without pictures).
fn lines(world: &World, root: Entity, look: &ModelLook, facts: &ModelFacts) -> Option<(GizmoAsset, GizmoAsset)> {
    world.get_resource::<Assets<GizmoAsset>>()?;
    let (mut within, mut over) = (GizmoAsset::new(), GizmoAsset::new());
    let size = (facts.high - facts.low).max_element().max(0.01);
    if look.grid {
        let step = facts.grid_step();
        // As far as the model goes, and half as far again.
        let reach = facts.low.abs().max(facts.high.abs());
        let count = ((reach.x.max(reach.z) * 1.5 / step).ceil() as i32).clamp(5, 60);
        let far = count as f32 * step;
        for nth in -count..=count {
            let (at, colour) = (nth as f32 * step, if nth == 0 { GRID_MIDDLE } else { GRID });
            within.line(Vec3::new(at, 0.0, -far), Vec3::new(at, 0.0, far), colour);
            within.line(Vec3::new(-far, 0.0, at), Vec3::new(far, 0.0, at), colour);
        }
    }
    if look.bounds {
        within.cuboid(Transform::from_translation((facts.low + facts.high) / 2.0).with_scale(facts.high - facts.low), BOUNDS);
    }
    if let Some(collision) = look.solid {
        // Its collision parts instead of what's drawn, if it has them (but for Not Solid).
        let mut parts: Vec<(Entity, ModelCollision)> = facts.parts.iter().map(|part| (part.entity, collision)).collect();
        let made = collision_parts(world, root);
        if !made.is_empty() {
            parts = made.into_iter().map(|(part, shape)| (part, if collision == ModelCollision::None { collision } else { shape })).collect();
        }
        for (part, collision) in parts {
            let corners = solid_triangles(world, root, part, collision);
            edges(&corners, collision != ModelCollision::Triangles).into_iter().for_each(|[a, b]| within.line(a, b, SOLID));
        }
    }
    if look.bones {
        draw_bones(&mut over, world, root, &facts.places, size);
    }
    for (nth, place) in look.points.iter().enumerate() {
        let Some(place) = place.now(world, root) else { continue };
        let chosen = look.point == Some(nth);
        let long = size * if chosen { 0.1 } else { 0.05 };
        for (axis, colour) in AXES {
            over.line(place.translation, place.translation + place.rotation * axis * long, colour);
        }
        if chosen {
            over.sphere(Isometry3d::from_translation(place.translation), long * 0.2, look.accent);
        }
    }
    Some((within, over))
}

/// A line from each bone to the one it's on, and a small ball at each.
fn draw_bones(lines: &mut GizmoAsset, world: &World, root: Entity, places: &[ModelPlace], size: f32) {
    let now: Vec<Vec3> = places.iter().map(|place| place_in(world, root, place.entity).map_or(place.place.translation, |now| now.translation.into())).collect();
    for (bone, at) in places.iter().zip(&now).filter(|(place, _)| place.bone) {
        lines.sphere(Isometry3d::from_translation(*at), size * 0.008, BONES).resolution(8);
        if let Some(on) = bone.on.filter(|on| places[*on].bone) {
            lines.line(now[on], *at, BONES);
        }
    }
}

/// The edges of triangles, each once; with `only_corners` not those across a flat side.
fn edges(corners: &[Vec3], only_corners: bool) -> Vec<[Vec3; 2]> {
    // (Minus nothing is nothing.)
    let key = |at: Vec3| (at + Vec3::ZERO).to_array().map(f32::to_bits);
    let mut known: HashMap<[[u32; 3]; 2], (Vec3, bool, usize)> = HashMap::new();
    let mut edges = Vec::new();
    for triangle in corners.chunks_exact(3) {
        let faces = (triangle[1] - triangle[0]).cross(triangle[2] - triangle[0]).normalize_or_zero();
        for (a, b) in [(0, 1), (1, 2), (2, 0)].map(|(a, b)| (triangle[a], triangle[b])) {
            let mut ends = [key(a), key(b)];
            ends.sort();
            match known.get_mut(&ends) {
                Some((other, flat, _)) => *flat &= other.dot(faces) > 0.9999,
                None => {
                    known.insert(ends, (faces, true, edges.len()));
                    edges.push([a, b]);
                }
            }
        }
    }
    if only_corners {
        let across: HashSet<usize> = known.values().filter(|(_, flat, _)| *flat).map(|(_, _, nth)| *nth).collect();
        let mut nth = 0;
        edges.retain(|_| (!across.contains(&nth), nth += 1).0);
    }
    edges
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What's shown as solid is what physics has: nothing for a mesh it can't use, and
    /// no slant, which it drops too.
    #[test]
    fn solid_is_drawn_as_physics_has_it() {
        let mut world = World::new();
        let mut meshes = Assets::<Mesh>::default();
        let whole = Mesh::from(Cuboid::from_length(1.0));
        let loose = whole.clone().with_duplicated_vertices();
        assert!(loose.indices().is_none());
        let (whole, loose) = (meshes.add(whole), meshes.add(loose));
        world.insert_resource(meshes);
        let root = world.spawn(Transform::default()).id();
        let tall = world.spawn((Transform::from_scale(Vec3::new(1.0, 3.0, 1.0)), ChildOf(root))).id();
        let turned = Transform::from_rotation(Quat::from_rotation_z(0.6));
        let part = world.spawn((turned, Mesh3d(whole), ChildOf(tall))).id();
        let unusable = world.spawn((turned, Mesh3d(loose), ChildOf(tall))).id();

        // As `physics::build_colliders` puts them.
        let at = GlobalTransform::from(Affine3A::from_scale(Vec3::new(1.0, 3.0, 1.0)) * turned.compute_affine()).compute_transform();
        let corners: Vec<Vec3> = (0..8).map(|i| [1, 2, 4].map(|bit| if i & bit == 0 { -0.5 } else { 0.5 })).map(|at_rest| at.transform_point(at_rest.into())).collect();
        for collision in [ModelCollision::Triangles, ModelCollision::Hull, ModelCollision::Box] {
            let solid = solid_triangles(&world, root, part, collision);
            assert!(solid.len() >= 36);
            for corner in solid {
                assert!(corners.iter().any(|at| at.distance(corner) < 1e-4), "{collision:?}: {corner}");
            }
        }
        assert!(solid_triangles(&world, root, unusable, ModelCollision::Triangles).is_empty());
        assert!(solid_triangles(&world, root, part, ModelCollision::None).is_empty());
    }
}
