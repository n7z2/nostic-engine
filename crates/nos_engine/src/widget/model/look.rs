//! A model looked at on its own in a tool, as the editor's Model tab does (Unreal's
//! Static Mesh Editor and Skeleton Editor): the same small scene as a widget's model
//! ([`super`]), drawn into a picture the tool shows ([`LookedAt::picture`]), and only
//! when something seen in it changed. Here the model stays as it is and the camera goes
//! around it ([`ModelLook`]), and what isn't drawn in a game is drawn with it: the
//! floor's grid, what's solid, its bounds, its triangles, bones and points.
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
    actor::parts_of_model,
    import::{files_of_gltf, reimport::Reimports, ModelCollision},
    models::text_of_model,
    physics::{own_parts, simple_triangles, triangles_of},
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
    /// The points shown, as small axes, and the chosen one of them.
    pub points: Vec<Transform>,
    pub point: Option<usize>,
    /// The part whose triangles are shown as chosen ([`ModelPart::entity`]).
    pub part: Option<Entity>,
    /// Another model shown with it, at this place: a hat tried on a point.
    pub tried: Option<(String, Transform)>,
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
            points: Vec::new(),
            point: None,
            part: None,
            tried: None,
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
        Self { size: UVec2::ZERO, around: 0.0, above: 0.0, target: Vec3::ZERO, distance: 0.0, tried: None, ..self.clone() }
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

/// What a model has, as it's drawn at rest.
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
    pub name: String,
    pub bone: bool,
    /// The one it's under, by its number among [`ModelFacts::places`].
    pub on: Option<usize>,
    /// From the model's root, without a size.
    pub place: Transform,
}

/// What's read from a model's file itself.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FileFacts {
    /// With the data and textures beside a `.gltf`.
    pub bytes: u64,
    /// Its clips' names and lengths in seconds.
    pub clips: Vec<(String, f32)>,
    /// Its textures' names, by their number in it.
    textures: Vec<String>,
}

impl ModelFacts {
    /// Metres between two lines of the floor: 1, or less for something small.
    pub fn grid_step(&self) -> f32 {
        let widest = (self.high - self.low).max_element();
        if widest > 2.0 { 1.0 } else if widest > 0.2 { 0.1 } else { 0.01 }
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
        let (accessors, images) = (list("accessors"), list("images"));
        let length = |clip: &serde_json::Value| {
            let keys = clip["samplers"].as_array().into_iter().flatten().filter_map(|sampler| accessors.get(sampler["input"].as_u64()? as usize));
            keys.filter_map(|keys| keys["max"][0].as_f64()).fold(0.0, f64::max) as f32
        };
        let name = |one: &serde_json::Value| one["name"].as_str().filter(|name| !name.is_empty()).map(str::to_owned);
        let image = |texture: &serde_json::Value| name(images.get(texture["source"].as_u64()? as usize)?).or_else(|| name(texture));
        Self {
            bytes,
            clips: list("animations").iter().enumerate().map(|(nth, clip)| (name(clip).unwrap_or(format!("Anim{nth}")), length(clip))).collect(),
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
    world.get_resource::<Assets<Mesh>>()?.get(&world.get::<Mesh3d>(part)?.0)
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
    let corners = simple_triangles(mesh, collision).or_else(|| triangles_of(mesh)).unwrap_or_default();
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
            facts.places.push(ModelPlace { name: name.to_string(), bone: only_bones || bones.contains(&part), on, place });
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
    drawn: Option<(ModelLook, Arc<ModelFacts>)>,
}

/// Whether [`look_at_models`] has anything to do: it keeps the frame's other systems
/// waiting, so a model that's still, or that nobody sees, goes without it.
pub(super) fn looks_to_do(
    looks: Query<(&ModelLook, &LookedAt, &StagesOf)>,
    stages: Query<(&Stage, Option<&Helpers>)>,
    places: Query<&Transform>,
) -> bool {
    looks.iter().any(|(look, at, of)| {
        let Some((stage, helpers)) = of.0.first().and_then(|stage| stages.get(*stage).ok()) else { return false };
        if stage.ball.is_none() && at.facts.is_some() {
            return true;
        }
        let tried = match (&look.tried, &stage.tried) {
            (Some((model, place)), Some((now, holder))) => model == now && places.get(*holder).is_ok_and(|at| at == place),
            (wanted, now) => wanted.is_none() && now.is_none(),
        };
        let drawn = || match (&at.facts, helpers.and_then(|helpers| helpers.drawn.as_ref())) {
            (Some(facts), Some((drawn, of))) => *drawn == look.helpers() && Arc::ptr_eq(of, facts),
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

fn try_model(world: &mut World, stage: Entity, tried: Option<&(String, Transform)>) {
    let Some(now) = world.get::<Stage>(stage).map(|stage| stage.tried.as_ref().map(|(model, holder)| (model.clone(), *holder))) else { return };
    if now.as_ref().map(|(model, _)| model) != tried.map(|(model, _)| model) {
        if let Some((_, old)) = now {
            world.entity_mut(old).despawn();
        }
        let made = tried.map(|(model, place)| {
            let scene: Handle<Scene> = world.resource::<AssetServer>().load(GltfAssetLabel::Scene(0).from_asset(model.clone()));
            let holder = world.spawn((Name::new("Tried On"), Effect, ChildOf(stage), *place, Visibility::default(), SceneRoot(scene))).id();
            (model.clone(), holder)
        });
        if let Some(mut stage) = world.get_mut::<Stage>(stage) {
            (stage.tried, stage.drawn) = (made, None);
        }
    } else if let Some(((_, holder), (_, place))) = now.zip(tried) {
        world.get_mut::<Transform>(holder).into_iter().for_each(|mut at| {
            at.set_if_neq(*place);
        });
    }
}

fn draw_helpers(world: &mut World, stage: Entity, root: Entity, look: ModelLook, facts: Arc<ModelFacts>) {
    let before = world.get::<Helpers>(stage).and_then(|helpers| helpers.drawn.as_ref());
    if before.is_some_and(|(drawn, of)| *drawn == look && Arc::ptr_eq(of, &facts)) {
        return;
    }
    let same_parts = before.is_some_and(|(_, of)| Arc::ptr_eq(of, &facts));
    let wires = |look: &ModelLook| (look.triangles, look.part, look.accent);
    if !(same_parts && before.is_some_and(|(drawn, _)| wires(drawn) == wires(&look))) {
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
    world.entity_mut(stage).insert(Helpers { within, over, drawn: Some((look, facts)) });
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
        for part in &facts.parts {
            let corners = solid_triangles(world, root, part.entity, collision);
            edges(&corners, collision != ModelCollision::Triangles).into_iter().for_each(|[a, b]| within.line(a, b, SOLID));
        }
    }
    if look.bones {
        draw_bones(&mut over, &facts.places, size);
    }
    for (nth, place) in look.points.iter().enumerate() {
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
fn draw_bones(lines: &mut GizmoAsset, places: &[ModelPlace], size: f32) {
    for bone in places.iter().filter(|place| place.bone) {
        let at = bone.place.translation;
        lines.sphere(Isometry3d::from_translation(at), size * 0.008, BONES).resolution(8);
        if let Some(on) = bone.on.map(|on| &places[on]).filter(|on| on.bone) {
            lines.line(on.place.translation, at, BONES);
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
