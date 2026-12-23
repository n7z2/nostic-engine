//! Many copies of a mesh in one model: grass, plants and trees scattered in
//! Blender. Unreal: an instanced static mesh, or foliage.
//!
//! A mesh that's in a model's file [`LEAST_COPIES`] times or more (linked
//! duplicates, particles, geometry nodes' instances: all are many nodes with one
//! mesh, or a list of places) is found when the model is placed. Each copy stays
//! a part of the model, so the object is selected, moved and deleted as any, but
//! all copies of a mesh keep the same mesh and material. Bevy then draws all that
//! are in view with one draw, whatever lights them, and leaves out each copy
//! outside the view by itself, which is finer than chunks would be. Ground is cut
//! into chunks in Blender: each mesh of it is left out by itself.
//!
//! Lit per vertex, a static mesh has its light in its own vertex colours. Copies
//! share theirs, so each gets one colour of light with a direction instead, as
//! moving things do ([`crate::object_light`]): four bytes a copy, worked out when
//! light is baked ([`light_copies`]). A clump is small beside the half metre or so
//! between the corners the ground under it is lit at; a mesh a light's edge should
//! show on, like a row of pillars, is set to be drawn apart.
//!
//! What each kind of copy does is set per mesh ([`CopySettings`]). Objects of any
//! kind can be hidden beyond a distance too ([`HideBeyond`]).

use std::{
    collections::{HashMap, HashSet},
    time::Instant,
};

use bevy::{
    ecs::system::SystemParam,
    pbr::{ExtractMeshesSet, MeshesToReextractNextFrame},
    prelude::*,
    render::{
        mesh::{morph::MeshMorphWeights, skinning::SkinnedMesh, MeshTag},
        primitives::Aabb,
        sync_world::MainEntity,
        view::{extract_visibility_ranges, RenderVisibilityRanges, VisibilityRange},
        Extract, RenderApp,
    },
    scene::SceneInstanceReady,
    tasks::{ComputeTaskPool, ParallelSlice},
    transform::TransformSystem,
};
use serde::{Deserialize, Serialize};

use crate::{
    anim::AnimatedModel,
    bake::{bake_vertex_lighting, BakeCountdown, StaticGeometry, StaticOccluders},
    level::{LevelObject, ObjectKind},
    object_light::{all_around, light_at},
    physics::{collision_part_shape, object_of, parts_of},
    render::{
        draw_mode,
        leaves::Leaves,
        light_groups::{LightGroups, ObjectGroups},
        lighting::{self, CastsNoShadow},
        texture_layers::{has_colors, OwnMesh, SECOND_COLORS},
        time_of_day::EnvironmentNow,
        wind::{self, Sway, Sways},
        Lamp, LightMobility, NosCamera, NosMaterial, NosPointLight,
    },
    shadows::Effect,
};

/// How many times a mesh has to be in a model for its copies to be drawn
/// together. Fewer are ordinary parts, each with baked light of its own at every
/// corner: the four legs of a table, a dozen columns.
pub const LEAST_COPIES: usize = 50;

/// Copies' far ends are this many different distances, so that they thin out.
const STEPS: u32 = 16;

pub struct CopiesPlugin;

impl Plugin for CopiesPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(find_copies)
            .add_systems(
                Update,
                (follow_settings, hide_far_parts, draw_as_they_are_now).chain().before(lighting::cast_shadows_as_told).before(bake_vertex_lighting),
            )
            .add_systems(
                PostUpdate,
                light_copies
                    .after(TransformSystem::TransformPropagate)
                    .after(draw_mode::tag_collision)
                    .before(wind::hold_swaying)
                    .run_if(resource_exists::<StaticOccluders>)
                    .run_if(lighting::per_vertex)
                    .run_if(draw_mode::not_drawing_collision),
            );
        if let Some(render) = app.get_sub_app_mut(RenderApp) {
            render.add_systems(ExtractSchedule, follow_new_distances.after(extract_visibility_ranges).before(ExtractMeshesSet));
        }
    }
}

// ---------------------------------------------------------------------------
// Settings
// ---------------------------------------------------------------------------

/// How the copies of one mesh of a model are treated. Saved in the level only
/// for meshes set otherwise than the default.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CopySettings {
    /// The mesh's name in Blender.
    pub mesh: String,
    /// Drawn together, with one colour of baked light each. Off: each is an
    /// ordinary part, with baked light of its own at every corner, and solid.
    #[serde(skip_serializing_if = "is_on")]
    pub together: bool,
    /// Hidden with distance. Unreal: Instance Start / End Cull Distance.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hide: Option<HideDistance>,
    /// Whether they cast shadows, if their object does. Baked, only copies of
    /// [`LEAST_SHADOW_SIZE`] or more do.
    #[serde(skip_serializing_if = "is_on")]
    pub casts_shadow: bool,
    /// Whether things bump into them. `None`: unless they're all cut out
    /// ([`CopyKind::is_solid_unless_set`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub solid: Option<bool>,
    /// How they sway in the wind, each held at its own origin; `None` as parts of
    /// their object, with it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sway: Option<Sway>,
    /// How they're lit and drawn as leaves or grass; `None` as their object is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub leaves: Option<Leaves>,
}

fn is_on(switch: &bool) -> bool {
    *switch
}

impl Default for CopySettings {
    fn default() -> Self {
        Self { mesh: String::new(), together: true, hide: None, casts_shadow: true, solid: None, sway: None, leaves: None }
    }
}

/// Distances from the camera, in metres, between which copies thin out.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct HideDistance {
    /// All of them are shown up to here, or to `gone` if that's nearer.
    pub from: f32,
    /// None are shown from here.
    pub gone: f32,
}

impl Default for HideDistance {
    fn default() -> Self {
        Self { from: 30.0, gone: 40.0 }
    }
}

impl HideDistance {
    /// When a copy is shown: up to its own distance between the two, one of
    /// [`STEPS`] by `turn`, fading out by dither before it. The first starts to
    /// fade at `from`, the last is gone at `gone`.
    fn range(self, turn: u32) -> VisibilityRange {
        let gone = self.gone.max(0.0);
        let from = self.from.clamp(0.0, gone);
        let step = (gone - from) / (STEPS + 1) as f32;
        let fades = from + step * (turn % STEPS) as f32;
        VisibilityRange { start_margin: 0.0..0.0, end_margin: fades..(fades + step * 2.0).min(gone), use_aabb: false }
    }
}

/// On a model: what's set for its copies ([`crate::level::LevelObjectData::copies`]).
#[derive(Component, Clone, Debug, Default, PartialEq)]
pub struct CopyChoices(pub Vec<CopySettings>);

impl CopyChoices {
    /// What's set for a mesh, or the default.
    pub fn of(&self, mesh: &str) -> CopySettings {
        let set = self.0.iter().find(|settings| settings.mesh == mesh);
        set.cloned().unwrap_or_else(|| CopySettings { mesh: mesh.into(), ..default() })
    }

    /// Sets it for a mesh; the default isn't kept.
    pub fn set(&mut self, settings: CopySettings) {
        self.0.retain(|other| other.mesh != settings.mesh);
        if settings != (CopySettings { mesh: settings.mesh.clone(), ..default() }) {
            self.0.push(settings);
            self.0.sort_by(|a, b| a.mesh.cmp(&b.mesh));
        }
    }
}

/// On any object: its parts are hidden further than this many metres from the
/// camera, each by its own middle ([`crate::level::LevelObjectData::hide_beyond`]).
/// Copies have distances of their own. Unreal: Desired Max Draw Distance.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct HideBeyond(pub f32);

// ---------------------------------------------------------------------------
// Finding them
// ---------------------------------------------------------------------------

/// On a model: the meshes it has many copies of, found when it was placed.
#[derive(Component, Clone, Debug, Default, PartialEq)]
pub struct ModelCopies(pub Vec<CopyKind>);

#[derive(Clone, Debug, PartialEq)]
pub struct CopyKind {
    pub mesh: String,
    pub count: usize,
    /// Every material of it in the file is cut out or see-through, as grass, reeds
    /// and leaf litter are.
    pub cut_out: bool,
}

impl CopyKind {
    /// Whether things bump into these copies when nothing is set: yes, as into any
    /// part of a model, unless all of it is cut out or see-through.
    pub fn is_solid_unless_set(&self) -> bool {
        !self.cut_out
    }
}

/// The materials a model's parts have in its file, read as it's placed: before
/// they're made the engine's (Project Settings > Rendering > PS2 Materials) or get
/// a [`Look`](crate::look::Look), so it's the same at every load whatever those are.
#[derive(SystemParam)]
struct FileMaterials<'w, 's> {
    parts: Query<'w, 's, (Option<&'static MeshMaterial3d<StandardMaterial>>, Option<&'static MeshMaterial3d<NosMaterial>>)>,
    from_files: Option<Res<'w, Assets<StandardMaterial>>>,
    ours: Option<Res<'w, Assets<NosMaterial>>>,
}

impl FileMaterials<'_, '_> {
    /// Whether a part is cut out or see-through; not if its material isn't known.
    fn is_cut_out(&self, part: Entity) -> bool {
        let Ok((from_file, ours)) = self.parts.get(part) else { return false };
        let from_file = from_file.and_then(|own| Some(self.from_files.as_ref()?.get(&own.0)?.alpha_mode));
        let alpha = from_file.or_else(|| Some(self.ours.as_ref()?.get(&ours?.0)?.alpha_mode));
        alpha.is_some_and(|alpha| alpha != AlphaMode::Opaque)
    }
}

/// A mesh of a copy that's drawn together with the others. Not [`StaticGeometry`],
/// whatever its object is: baking would give it a mesh of its own.
#[derive(Component, Clone, Copy, Debug)]
pub struct ModelCopy {
    /// The model it's part of.
    pub object: Entity,
    /// The copy: a mesh with several materials has a part for each.
    copy: Entity,
    /// Its place in [`ModelCopies`].
    pub kind: usize,
    /// Which of the [`STEPS`] it's hidden at.
    turn: u32,
    /// Things bump into it: as set, or by its material ([`CopySettings::solid`]).
    pub solid: bool,
}

/// A model was placed (or built anew, its file changed): finds the meshes it has
/// many copies of. They're marked before anything else sees them. Animated
/// models' parts may move, so they're left as they are.
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
fn find_copies(
    trigger: Trigger<SceneInstanceReady>,
    mut commands: Commands,
    objects: Query<(&LevelObject, Option<&CopyChoices>), (With<SceneRoot>, Without<AnimatedModel>)>,
    (children, level, names): (Query<&Children>, Query<(), With<LevelObject>>, Query<&Name>),
    parts: Query<(&Mesh3d, Option<&Name>, Has<SkinnedMesh>, Has<MeshMorphWeights>)>,
    surfaces: FileMaterials,
    cameras: Query<&Projection, With<NosCamera>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut told: Local<HashSet<(String, String)>>,
) {
    let object = trigger.target();
    let Ok((level_object, choices)) = objects.get(object) else { return };
    let mut by_mesh: HashMap<AssetId<Mesh>, Vec<(Entity, Vec<Entity>)>> = HashMap::new();
    // (Something attached to it has its own.)
    let own = parts_of(object, |e| children.get(e).map(|c| c.to_vec()).unwrap_or_default(), |e| level.contains(e));
    for node in own.into_iter().skip(1) {
        let of_node: Vec<Entity> = children.get(node).map_or(Vec::new(), |c| c.iter().filter(|e| parts.contains(*e)).collect());
        if of_node.iter().any(|e| parts.get(*e).is_ok_and(|(.., skinned, morphs)| skinned || morphs)) {
            continue;
        }
        // Collision made in Blender isn't drawn (`physics::CollisionPart`), however many.
        let collision = |e: Entity| names.get(e).is_ok_and(|name| collision_part_shape(name.as_str()).is_some());
        if collision(node) || of_node.iter().any(|e| collision(*e)) {
            continue;
        }
        if let Some((mesh, ..)) = of_node.first().and_then(|e| parts.get(*e).ok()) {
            by_mesh.entry(mesh.0.id()).or_default().push((node, of_node));
        }
    }
    by_mesh.retain(|_, copies| copies.len() >= LEAST_COPIES);
    let mut by_name: Vec<(String, Vec<(Entity, Vec<Entity>)>)> = by_mesh
        .into_values()
        .map(|copies| {
            let of_first = &copies[0].1;
            let name = of_first.first().and_then(|e| parts.get(*e).ok()?.1).map_or("Mesh", Name::as_str);
            // Bevy numbers the parts of a mesh with several materials.
            let name = if of_first.len() > 1 { name.rsplit_once('.').map_or(name, |(mesh, _)| mesh) } else { name };
            (name.to_owned(), copies)
        })
        .collect();
    by_name.sort();

    let mut found = ModelCopies::default();
    let mut shared: HashMap<AssetId<Mesh>, Option<Handle<Mesh>>> = HashMap::new();
    let flat = seen_flat(&cameras);
    for (mesh, copies) in &by_name {
        // All of it: a tree's trunk is opaque, so its cut-out leaves are solid too.
        let cut_out = copies[0].1.iter().all(|part| surfaces.is_cut_out(*part));
        // Two meshes of one name are set as one.
        match found.0.last_mut().filter(|kind| kind.mesh == *mesh) {
            Some(kind) => {
                kind.count += copies.len();
                kind.cut_out &= cut_out;
            }
            None => found.0.push(CopyKind { mesh: mesh.clone(), count: copies.len(), cut_out }),
        }
    }
    for (mesh, copies) in by_name {
        let Some(kind) = found.0.iter().position(|kind| kind.mesh == mesh) else { continue };
        let settings = choices.map_or_else(default, |choices| choices.of(&mesh));
        if !settings.together {
            continue;
        }
        let solid = settings.solid.unwrap_or(found.0[kind].is_solid_unless_set());
        if let ObjectKind::Model { path, .. } = &level_object.0 {
            if told.insert((path.clone(), mesh.clone())) {
                info!(
                    "{path}: {} copies of {mesh:?} are drawn together, each with one colour of baked light, and {}. In \
                     Properties > Copies of {mesh}, turn off Draw together for baked light at every corner; Solid says \
                     whether things bump into them",
                    copies.len(),
                    if solid { "solid" } else { "not solid, as grass isn't" }
                );
            }
        }
        for (i, (copy, of_copy)) in copies.into_iter().enumerate() {
            // The next one in the list, often a neighbour in the field, goes at
            // quite another distance.
            let turn = (i as u32 % STEPS) * 7 % STEPS;
            for part in of_copy {
                let Ok((own, ..)) = parts.get(part) else { continue };
                let mut entity = commands.entity(part);
                let plain = shared.entry(own.0.id()).or_insert_with(|| {
                    let plain = without_colors(meshes.get(&own.0)?)?;
                    Some(meshes.add(plain))
                });
                if let Some(plain) = plain {
                    entity.insert((Mesh3d(plain.clone()), OwnMesh(own.0.clone())));
                }
                set_up(&mut entity, ModelCopy { object, copy, kind, turn, solid }, &settings, flat);
            }
        }
    }
    if found.0.is_empty() {
        commands.entity(object).remove::<ModelCopies>();
    } else {
        commands.entity(object).insert(found);
    }
}

/// A mesh without the colours painted on it, which would be taken for baked light
/// and glow in the dark; `None` if it has none. Texture layers still find them on
/// the mesh as it came ([`OwnMesh`]).
fn without_colors(mesh: &Mesh) -> Option<Mesh> {
    if !has_colors(mesh) {
        return None;
    }
    let mut mesh = mesh.clone();
    mesh.remove_attribute(Mesh::ATTRIBUTE_COLOR);
    mesh.remove_attribute(SECOND_COLORS);
    Some(mesh)
}

/// Seen from straight above or from a side in the editor, nothing is hidden by
/// distance: that camera is far from everything.
fn seen_flat(cameras: &Query<&Projection, With<NosCamera>>) -> bool {
    cameras.iter().any(|projection| matches!(projection, Projection::Orthographic(_)))
}

/// Gives a copy what's set for its mesh.
fn set_up(entity: &mut EntityCommands, copy: ModelCopy, settings: &CopySettings, flat: bool) {
    entity.insert(copy);
    match settings.hide.filter(|_| !flat) {
        Some(hide) => entity.insert(hide.range(copy.turn)),
        None => entity.remove::<VisibilityRange>(),
    };
    if settings.casts_shadow {
        entity.remove::<CastsNoShadow>();
    } else {
        entity.insert(CastsNoShadow);
    }
}

/// Follows edits of what's set for copies. Copies drawn apart (or together again)
/// are other things than before, so the model is built anew for that.
#[allow(clippy::type_complexity)]
fn follow_settings(
    mut commands: Commands,
    changed: Query<Entity, Changed<CopyChoices>>,
    mut removed: RemovedComponents<CopyChoices>,
    mut models: Query<(Entity, &ModelCopies, Option<&CopyChoices>, &mut SceneRoot, Has<StaticGeometry>)>,
    copies: Query<(Entity, &ModelCopy)>,
    cameras: Query<&Projection, With<NosCamera>>,
    bake: Option<ResMut<BakeCountdown>>,
    mut was_flat: Local<bool>,
) {
    let flat = seen_flat(&cameras);
    let turned = std::mem::replace(&mut *was_flat, flat) != flat;
    let mut edited: Vec<Entity> = changed.iter().chain(removed.read()).collect();
    if turned {
        edited = models.iter().map(|(entity, ..)| entity).collect();
    }
    let mut bake = bake;
    for object in edited {
        let Ok((_, found, choices, mut model, is_static)) = models.get_mut(object) else { continue };
        let settings: Vec<CopySettings> =
            found.0.iter().map(|kind| choices.map_or_else(default, |choices| choices.of(&kind.mesh))).collect();
        let of_object: Vec<(Entity, ModelCopy)> =
            copies.iter().filter(|(_, copy)| copy.object == object).map(|(entity, copy)| (entity, *copy)).collect();
        let is_together = |kind: usize| of_object.iter().any(|(_, copy)| copy.kind == kind);
        if settings.iter().enumerate().any(|(kind, settings)| settings.together != is_together(kind)) {
            model.set_changed();
            if let Some(bake) = bake.as_mut().filter(|_| is_static) {
                bake.0 = Some(20);
            }
            continue;
        }
        for (entity, copy) in of_object {
            let set = &settings[copy.kind];
            let solid = set.solid.unwrap_or(found.0[copy.kind].is_solid_unless_set());
            set_up(&mut commands.entity(entity), ModelCopy { solid, ..copy }, set, flat);
        }
    }
}

/// Follows [`HideBeyond`] of objects, for all their parts but copies.
#[allow(clippy::type_complexity)]
fn hide_far_parts(
    mut commands: Commands,
    changed: Query<Entity, Changed<HideBeyond>>,
    mut removed: RemovedComponents<HideBeyond>,
    new: Query<Entity, Added<Mesh3d>>,
    (objects, level): (Query<(Entity, &HideBeyond)>, Query<(), With<LevelObject>>),
    parents: Query<&ChildOf>,
    children: Query<&Children>,
    parts: Query<(), (With<Mesh3d>, Without<ModelCopy>, Without<Effect>)>,
    cameras: Query<&Projection, With<NosCamera>>,
    mut was_flat: Local<bool>,
) {
    let flat = seen_flat(&cameras);
    let turned = std::mem::replace(&mut *was_flat, flat) != flat;
    let mut edited: Vec<Entity> = changed.iter().chain(removed.read()).collect();
    if !objects.is_empty() {
        // (Something attached to another has its own distance.)
        let of = |part: Entity| object_of(part, |e| parents.get(e).ok().map(ChildOf::parent), |e| level.contains(e));
        let of_new = new.iter().map(of);
        edited.extend(of_new.filter(|object| objects.contains(*object)));
        edited.extend(objects.iter().filter(|_| turned).map(|(object, _)| object));
        edited.sort();
        edited.dedup();
    }
    for object in edited {
        let beyond = objects.get(object).ok().map(|(_, beyond)| beyond.0).filter(|_| !flat);
        let own = parts_of(object, |e| children.get(e).map(|c| c.to_vec()).unwrap_or_default(), |e| level.contains(e));
        for part in own.into_iter().filter(|e| parts.contains(*e)) {
            let Ok(mut part) = commands.get_entity(part) else { continue };
            match beyond {
                Some(beyond) => part.insert(VisibilityRange { use_aabb: true, ..VisibilityRange::abrupt(0.0, beyond.max(0.0)) }),
                None => part.remove::<VisibilityRange>(),
            };
        }
    }
}

/// Bevy keeps every distance in one table, and numbers it anew when any of them
/// changes or goes; but a mesh keeps the number it had until something of its own
/// changes, and would fade by another's distances. So all of them are sent again,
/// in the same frame.
fn follow_new_distances(
    table: Res<RenderVisibilityRanges>,
    hidden: Extract<Query<Entity, (With<VisibilityRange>, With<Mesh3d>)>>,
    again: Option<ResMut<MeshesToReextractNextFrame>>,
) {
    // Not there where Bevy sends every mesh each frame.
    let Some(mut again) = again.filter(|_| table.is_changed()) else { return };
    again.extend(hidden.iter().map(MainEntity::from));
}

/// Bevy 0.16 chooses a shader for a mesh only when its mesh or material changes:
/// one that fades out with distance from now on needs another.
fn draw_as_they_are_now(
    changed: Query<Entity, Changed<VisibilityRange>>,
    mut removed: RemovedComponents<VisibilityRange>,
    mut meshes: Query<&mut Mesh3d>,
) {
    for entity in changed.iter().chain(removed.read()) {
        if let Ok(mut mesh) = meshes.get_mut(entity) {
            mesh.set_changed();
        }
    }
}

// ---------------------------------------------------------------------------
// Baked light
// ---------------------------------------------------------------------------

/// The least size, in metres (its longest side), of a copy that casts a baked
/// shadow. The ground is lit at corners about half a metre apart: a clump of
/// grass would leave no shadow there, only specks.
pub const LEAST_SHADOW_SIZE: f32 = 1.0;

/// Whether a copy of these bounds is big enough for a baked shadow, whichever way
/// it's turned.
pub(crate) fn casts_baked_shadow(bounds: &Aabb, at: &GlobalTransform) -> bool {
    let size = Vec3::from(bounds.half_extents) * 2.0 * at.compute_transform().scale.abs();
    size.max_element() >= LEAST_SHADOW_SIZE
}

/// Light packed for a copy's `MeshTag` ([`crate::object_light::ObjectLight::pack`]),
/// kept for when the tag is used for something else.
#[derive(Component, Clone, Copy, PartialEq)]
struct CopyLight(u32);

/// The box around something, along the world's axes.
pub fn world_box(bounds: &Aabb, at: &GlobalTransform) -> (Vec3, Vec3) {
    let affine = at.affine();
    let middle = affine.transform_point3(bounds.center.into());
    let half = affine.matrix3.abs() * bounds.half_extents;
    (middle - Vec3::from(half), middle + Vec3::from(half))
}

/// Where in its box a copy's light is worked out: at its middle and around it
/// above, not at one place only, so it's partly lit at a shadow's edge; nothing
/// low, where it may stand in sloping ground.
fn places_in((low, high): (Vec3, Vec3)) -> [Vec3; 5] {
    let (middle, half) = ((low + high) / 2.0, (high - low) / 2.0);
    [(0.0, 0.0, 0.0), (0.5, 0.3, 0.2), (-0.2, 0.3, 0.5), (-0.5, 0.6, -0.2), (0.2, 0.6, -0.5)]
        .map(|(x, y, z)| middle + half * Vec3::new(x, y, z))
}

/// Lights copies that are drawn together when light is baked, and those placed
/// since (with what was in the way of light then): one colour and direction for
/// each, from the sun, the lamps and what's around it, as the bake lights the
/// ground. A copy isn't in its own way. Those of an object that isn't
/// [`StaticGeometry`] are lit with it, as it moves ([`crate::object_light`]).
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
fn light_copies(
    mut commands: Commands,
    occluders: Res<StaticOccluders>,
    env: EnvironmentNow,
    lights: Query<(&NosPointLight, &GlobalTransform), Without<Mesh3d>>,
    // New ones, and those View Mode > Collision took the tag of.
    without: Query<&ModelCopy, Or<(Without<CopyLight>, Without<MeshTag>)>>,
    stays: Query<(), With<StaticGeometry>>,
    mut copies: Query<(Entity, &ModelCopy, &Aabb, Option<&Sways>, &mut GlobalTransform, Option<&MeshTag>, Option<&CopyLight>), With<Mesh3d>>,
    groups: ObjectGroups,
) {
    let baked = occluders.is_changed();
    if !baked && !without.iter().any(|copy| stays.contains(copy.object)) {
        return;
    }
    let mut boxes: HashMap<Entity, ((Vec3, Vec3), LightGroups)> = HashMap::new();
    for (_, copy, bounds, sways, at, _, light) in &copies {
        if (baked || light.is_none()) && stays.contains(copy.object) {
            let (low, high) = world_box(Sways::at_rest(sways, bounds), &at);
            let (whole, _) = boxes.entry(copy.copy).or_insert_with(|| ((low, high), groups.of(copy.object)));
            *whole = (whole.0.min(low), whole.1.max(high));
        }
    }
    let start = Instant::now();
    let boxes: Vec<(Entity, ((Vec3, Vec3), LightGroups))> = boxes.into_iter().collect();
    // As the bake's, so that they match the ground.
    let lamps: Vec<Lamp> =
        lights.iter().filter(|(light, _)| light.mode != LightMobility::Dynamic).map(|(light, at)| Lamp::new(light, at)).collect();
    let env = &*env;
    let lit: HashMap<Entity, u32> = boxes
        .par_chunk_map(ComputeTaskPool::get_or_init(default), 64, |_, chunk| {
            let light = |(copy, (bounds, groups)): &(Entity, ((Vec3, Vec3), LightGroups))| {
                // What's around it from above, as for the ground it stands on: light
                // coming up from the ground would make it brighter than that.
                (*copy, light_at(&places_in(*bounds), all_around(48).take(24), &occluders, env, &lamps, *groups, occluders.own(*copy)).pack_keeping_hue())
            };
            chunk.iter().map(light).collect::<Vec<_>>()
        })
        .into_iter()
        .flatten()
        .collect();
    if !lit.is_empty() {
        info!("Baked the light of {} copies in {:.1} ms", lit.len(), start.elapsed().as_secs_f32() * 1000.0);
    }
    for (entity, copy, _, _, mut at, tag, light) in &mut copies {
        if !stays.contains(copy.object) {
            continue;
        }
        let Some(new) = lit.get(&copy.copy).copied().or(light.map(|light| light.0)) else { continue };
        if tag.map(|tag| tag.0) == Some(new) && light == Some(&CopyLight(new)) {
            continue;
        }
        commands.entity(entity).try_insert((MeshTag(new), CopyLight(new)));
        // Bevy 0.16 doesn't upload a new tag unless something else changed too.
        at.set_changed();
    }
}

impl ModelCopy {
    /// What's the same for every mesh of one copy.
    pub(crate) fn copy(&self) -> Entity {
        self.copy
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        bake::{BakePlugin, BakeSettings},
        level::{apply_object, object_data, spawn_object, LevelObjectData, Shape},
        look::LookPlugin,
        physics::ColliderBuilt,
        render::{draw_mode::{DrawMode, DrawModePlugin}, NosEnvironment},
        testing::test_app_with,
    };
    use bevy::{render::mesh::MeshPlugin, scene::ScenePlugin};

    /// How light with `normal` reads a tag, as the shader does.
    fn lit(tag: u32, normal: Vec3) -> Vec3 {
        let channel = |shift: u32| ((tag >> shift & 31) as f32 / 31.0).powi(2) * 2.0;
        let axis = |shift: u32| ((tag >> shift & 63) as f32 - 1.0) / 31.0 - 1.0;
        let (x, y) = (axis(15), axis(21));
        let mut direction = Vec3::new(x, y, 1.0 - x.abs() - y.abs());
        if direction.z < 0.0 {
            direction = Vec3::new((1.0 - y.abs()) * 1f32.copysign(x), (1.0 - x.abs()) * 1f32.copysign(y), direction.z);
        }
        let facing = normal.dot(direction.normalize()) * 0.5 + 0.5;
        let share = (tag >> 27) as f32 / 31.0;
        Vec3::new(channel(0), channel(5), channel(10)) * (1.0 + (facing * facing - 1.0) * share)
    }

    /// An app with everything copies have to do with, lit from straight above,
    /// and nothing in it.
    fn app() -> App {
        let mut app = test_app_with(60.0, (ScenePlugin, MeshPlugin, BakePlugin, LookPlugin, DrawModePlugin, CopiesPlugin));
        app.init_asset::<StandardMaterial>()
            .register_type::<Mesh3d>()
            .register_type::<MeshMaterial3d<NosMaterial>>()
            .register_type::<MeshMaterial3d<StandardMaterial>>()
            .register_type::<Visibility>()
            .register_type::<InheritedVisibility>()
            .register_type::<ViewVisibility>()
            .register_type::<Aabb>();
        *app.world_mut().resource_mut::<NosEnvironment>() = NosEnvironment {
            ambient_color: Color::WHITE,
            ambient_intensity: 0.2,
            sun_direction: Vec3::NEG_Y,
            sun_color: Color::WHITE,
            sun_intensity: 0.8,
            ..default()
        };
        app.world_mut().resource_mut::<BakeSettings>().bake_on_startup = false;
        app
    }

    /// A model as it's loaded: a node for each of `copies` of a box of `size`
    /// (with white painted on it, as Blender may write), and three of another mesh.
    fn model(app: &mut App, data: LevelObjectData, size: Vec3, copies: &[Vec3]) -> Entity {
        let ours = app.world_mut().resource_mut::<Assets<NosMaterial>>().add(NosMaterial::default());
        model_with(app, data, size, copies, &[MeshMaterial3d(ours)])
    }

    /// [`model`], each copy having a part for each of `materials`.
    fn model_with<M: Material>(app: &mut App, data: LevelObjectData, size: Vec3, copies: &[Vec3], materials: &[MeshMaterial3d<M>]) -> Entity {
        let world = app.world_mut();
        let cuboid = Mesh::from(Cuboid::from_size(size));
        let white = vec![[1.0f32; 4]; cuboid.count_vertices()];
        let mesh = world.resource_mut::<Assets<Mesh>>().add(cuboid.with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, white));
        let other = world.resource_mut::<Assets<Mesh>>().add(Cuboid::from_length(0.1));
        let mut scene = World::new();
        let root = scene.spawn((Transform::default(), Visibility::default())).id();
        let few = [(&other, Vec3::X * 90.0); 3];
        for (mesh, at) in copies.iter().map(|at| (&mesh, *at)).chain(few) {
            let name = Name::new(if *mesh == other { "Post" } else { "Grass" });
            let node = scene.spawn((ChildOf(root), Transform::from_translation(at), Visibility::default())).id();
            for material in if *mesh == other { &materials[..1] } else { materials } {
                // As Bevy names the parts of a mesh with several materials.
                let name = if materials.len() > 1 { Name::new(format!("{name}.Material")) } else { name.clone() };
                scene.spawn((ChildOf(node), name, Mesh3d(mesh.clone()), material.clone(), Transform::default(), Visibility::default()));
            }
        }
        let scene = world.resource_mut::<Assets<Scene>>().add(Scene::new(scene));
        let object = spawn_object(world, &data);
        world.entity_mut(object).insert(SceneRoot(scene));
        for _ in 0..4 {
            app.update();
        }
        object
    }

    fn data() -> LevelObjectData {
        let kind = ObjectKind::Model { path: "none.glb".into(), animated: false, autoplay: None };
        LevelObjectData { static_geometry: true, ..LevelObjectData::new("Meadow", default(), kind) }
    }

    fn row() -> Vec<Vec3> {
        (0..LEAST_COPIES).map(|i| Vec3::X * i as f32 * 2.0).collect()
    }

    fn copies(app: &mut App) -> Vec<Entity> {
        let world = app.world_mut();
        let mut all: Vec<_> =
            world.query::<(Entity, &ModelCopy, &GlobalTransform)>().iter(world).map(|(e, _, at)| (at.translation().x, e)).collect();
        all.sort_by(|a, b| a.0.total_cmp(&b.0));
        all.into_iter().map(|(_, entity)| entity).collect()
    }

    fn bake(app: &mut App) {
        app.world_mut().resource_mut::<BakeCountdown>().0 = Some(1);
        crate::testing::until_baked(app);
    }

    #[test]
    fn many_of_one_mesh_share_it_and_are_set_together() {
        let mut app = app();
        let object = model(&mut app, data(), Vec3::splat(0.4), &row());
        let found = ModelCopies(vec![CopyKind { mesh: "Grass".into(), count: LEAST_COPIES, cut_out: false }]);
        assert_eq!(app.world().get::<ModelCopies>(object), Some(&found), "not the three posts");
        bake(&mut app);
        let all = copies(&mut app);
        assert_eq!(all.len(), LEAST_COPIES);
        let mesh = app.world().get::<Mesh3d>(all[0]).unwrap().0.clone();
        for copy in &all {
            let copy = app.world().entity(*copy);
            assert_eq!(copy.get::<Mesh3d>().unwrap().0, mesh, "one mesh, after baking too");
            assert!(!copy.contains::<StaticGeometry>() && !copy.contains::<VisibilityRange>() && copy.contains::<MeshTag>());
        }
        let meshes = app.world().resource::<Assets<Mesh>>();
        assert!(!meshes.get(&mesh).unwrap().contains_attribute(Mesh::ATTRIBUTE_COLOR), "white would be taken for light");

        // Another colour on the whole model: still one material.
        let mut edited = object_data(app.world().entity(object)).unwrap();
        edited.look.tint = [1.0, 0.0, 0.0, 1.0];
        edited.copies =
            vec![CopySettings { mesh: "Grass".into(), hide: Some(HideDistance { from: 8.0, gone: 16.0 }), casts_shadow: false, ..default() }];
        apply_object(app.world_mut(), object, &edited);
        for _ in 0..3 {
            app.update();
        }
        assert_eq!(object_data(app.world().entity(object)).unwrap().copies, edited.copies);
        let material = app.world().get::<MeshMaterial3d<NosMaterial>>(all[0]).unwrap().0.clone();
        let mut ends = Vec::new();
        for copy in &all {
            let copy = app.world().entity(*copy);
            assert!(copy.get::<MeshMaterial3d<NosMaterial>>().unwrap().0 == material && copy.get::<Mesh3d>().unwrap().0 == mesh);
            assert!(copy.contains::<CastsNoShadow>());
            ends.push(copy.get::<VisibilityRange>().unwrap().end_margin.end);
        }
        ends.sort_by(f32::total_cmp);
        ends.dedup();
        assert_eq!((ends.len(), ends[15]), (16, 16.0), "each gone at another distance");

        // Set back: nothing left of it.
        edited.copies.clear();
        apply_object(app.world_mut(), object, &edited);
        app.update();
        assert!(all.iter().all(|e| !app.world().entity(*e).contains::<VisibilityRange>() && !app.world().entity(*e).contains::<CastsNoShadow>()));

        // Apart: ordinary static parts, baked each.
        edited.copies = vec![CopySettings { mesh: "Grass".into(), together: false, ..default() }];
        apply_object(app.world_mut(), object, &edited);
        for _ in 0..30 {
            app.update();
        }
        crate::testing::until_baked(&mut app);
        assert_eq!(copies(&mut app).len(), 0);
        assert_eq!(app.world().get::<ModelCopies>(object), Some(&found), "still listed, to set it back");
        let baked = app.world_mut().query::<(&Name, &crate::bake::LightBaked)>().iter(app.world()).filter(|(n, _)| n.as_str() == "Grass").count();
        assert_eq!(baked, LEAST_COPIES);
        edited.copies.clear();
        apply_object(app.world_mut(), object, &edited);
        for _ in 0..4 {
            app.update();
        }
        assert_eq!(copies(&mut app).len(), LEAST_COPIES);
    }

    #[test]
    fn fewer_are_ordinary_parts() {
        let mut app = app();
        let object = model(&mut app, data(), Vec3::splat(0.4), &row()[1..]);
        assert!(copies(&mut app).is_empty() && app.world().get::<ModelCopies>(object).is_none());
    }

    #[test]
    fn copies_of_whats_attached_arent_the_carriers() {
        let mut app = app();
        // It holds one with as many parts as make copies, but that aren't marked as such.
        let held = spawn_object(app.world_mut(), &LevelObjectData { static_geometry: false, ..data() });
        let mesh = app.world_mut().resource_mut::<Assets<Mesh>>().add(Cuboid::from_length(0.1));
        for _ in 0..LEAST_COPIES {
            let node = app.world_mut().spawn((Transform::default(), Visibility::default(), ChildOf(held))).id();
            app.world_mut().spawn((Name::new("Leaf"), Mesh3d(mesh.clone()), Transform::default(), Visibility::default(), ChildOf(node)));
        }
        let data = LevelObjectData { static_geometry: false, ..data() };
        let object = model(&mut app, data, Vec3::splat(0.4), &row()[1..]);
        assert!(app.world().get::<ModelCopies>(object).is_none());
        app.world_mut().entity_mut(held).insert(ChildOf(object));
        // Its file read again, with that one on it.
        let scene = app.world().get::<SceneRoot>(object).unwrap().0.clone();
        app.world_mut().entity_mut(object).insert(SceneRoot(scene));
        for _ in 0..4 {
            app.update();
        }
        assert!(copies(&mut app).is_empty() && app.world().get::<ModelCopies>(object).is_none());
    }

    #[test]
    fn copies_are_lit_as_the_ground_and_not_in_their_own_way() {
        for (size, stays) in [(0.4, true), (1.5, true), (1.5, false)] {
            let mut app = app();
            let cuboid = |size| ObjectKind::Primitive {
                shape: Shape::Cuboid { size },
                color: [1.0; 4],
                texture: None,
                glow: false,
                glow_brightness: 1.0,
                vertex_color_is_lighting: true,
            };
            // A roof over the first ten metres.
            for (at, size) in [(Vec3::new(50.0, -1.0, 0.0), [200.0, 0.1, 20.0]), (Vec3::new(0.0, 6.0, 0.0), [20.0, 0.1, 20.0])] {
                let data = LevelObjectData { static_geometry: true, ..LevelObjectData::new("Slab", Transform::from_translation(at), cuboid(size)) };
                spawn_object(app.world_mut(), &data);
            }
            model(&mut app, LevelObjectData { static_geometry: stays, ..data() }, Vec3::splat(size), &row());
            bake(&mut app);
            // Big ones are in others' way; small ones and ones that may move aren't.
            let occluders = app.world().resource::<StaticOccluders>();
            let below = Vec3::new(80.0, -0.95, 0.0);
            assert_eq!(occluders.hit_within(below, Vec3::Y, 4.0), stays && size > LEAST_SHADOW_SIZE);
            if !stays {
                continue; // lit with their object
            }
            let all = copies(&mut app);
            let up = |app: &App, i: usize| lit(app.world().get::<MeshTag>(all[i]).unwrap().0, Vec3::Y).x;
            let (shade, sun) = (up(&app, 1), up(&app, 40));
            assert!((0.02..0.3).contains(&shade), "{shade}: dark under the roof, not black");
            assert!((0.85..1.15).contains(&sun), "{sun}: as ground in the sun, 1.0, though it stands in its own box");
            // The view of what's solid takes their tags, and gives them back.
            let before = up(&app, 40);
            for mode in [DrawMode::Collision, DrawMode::Lit] {
                app.insert_resource(mode);
                for _ in 0..3 {
                    app.update();
                }
                let tag = app.world().get::<MeshTag>(all[40]).unwrap().0;
                assert_eq!(lit(tag, Vec3::Y).x == before, mode == DrawMode::Lit, "{mode:?} {tag}");
            }
            // A lamp lights them once they share a Light group with it.
            let light = NosPointLight { intensity: 2.0, range: 8.0, mode: LightMobility::Baked, shadows: false, groups: LightGroups::new(false, true, false), ..default() };
            let over = app.world().get::<GlobalTransform>(all[1]).unwrap().translation() + Vec3::Y * 2.0;
            app.world_mut().spawn((light, Transform::from_translation(over)));
            for (groups, brighter) in [(LightGroups::default(), false), (LightGroups::new(true, true, false), true)] {
                let object = app.world().get::<ModelCopy>(all[1]).unwrap().object;
                app.world_mut().entity_mut(object).insert(groups);
                bake(&mut app);
                let now = up(&app, 1);
                assert_eq!(now > shade + 0.1, brighter, "{now} of {shade} in {groups:?}");
            }
        }
    }

    #[test]
    fn a_copy_turned_is_no_bigger() {
        let clump = Aabb::from_min_max(Vec3::new(-0.4, 0.0, -0.4), Vec3::new(0.4, 0.6, 0.4));
        let casts = |turn: f32, scale: f32| {
            let at = Transform::from_scale(Vec3::splat(scale)).with_rotation(Quat::from_rotation_y(turn));
            casts_baked_shadow(&clump, &at.into())
        };
        assert_eq!([casts(0.0, 1.2), casts(0.8, 1.2), casts(0.8, 1.3)], [false, false, true]);
    }

    #[test]
    fn neighbours_in_one_light_keep_its_hue() {
        for i in 0..200 {
            let brightness = 0.05 + i as f32 * 0.006;
            let color = Vec3::new(1.0, 0.9, 0.75) * brightness;
            let light = crate::object_light::ObjectLight { color, direction: Vec3::ZERO };
            let off = lit(light.pack_keeping_hue(), Vec3::Y) / color;
            assert!((off / off.y - 1.0).abs().max_element() < 0.09 + 0.02 / brightness, "{color}: {off}");
            assert!((off.y - 1.0).abs() < 0.2 + 0.02 / brightness, "{color}: {off}");
        }
    }

    #[test]
    fn all_are_shown_to_the_first_distance_and_none_from_the_last() {
        let ranges = |from, gone| (0..STEPS).map(move |turn| HideDistance { from, gone }.range(turn).end_margin);
        let mut last = 8.0;
        for (i, range) in ranges(8.0, 25.0).enumerate() {
            assert_eq!((range.start, range.end), (8.0 + i as f32, 10.0 + i as f32), "evenly");
            last = range.end;
        }
        assert_eq!(last, 25.0);
        // The nearer of the two counts, whichever it is.
        assert!(ranges(30.0, 20.0).all(|range| range == (20.0..20.0)));
        assert!(ranges(30.0, 30.0).all(|range| range == (30.0..30.0)));
        assert!(ranges(-5.0, -1.0).all(|range| range == (0.0..0.0)));
    }

    /// Whether all copies of a model with these materials, as its file has them, have
    /// a shape to bump into; the same is said of it in Properties.
    fn are_solid(alphas: &[AlphaMode], size: Vec3, data: LevelObjectData, ours: bool) -> bool {
        let mut app = app();
        if ours {
            app.add_systems(Update, crate::render::convert_gltf_materials);
        }
        app.insert_resource(crate::render::NosRenderSettings { convert_gltf_materials: ours, ..default() });
        app.add_event::<AssetEvent<StandardMaterial>>();
        let mut materials = app.world_mut().resource_mut::<Assets<StandardMaterial>>();
        let materials: Vec<_> =
            alphas.iter().map(|alpha| MeshMaterial3d(materials.add(StandardMaterial { alpha_mode: *alpha, ..default() }))).collect();
        let set = data.copies.first().and_then(|set| set.solid);
        let object = model_with(&mut app, data, size, &row(), &materials);
        let all = copies(&mut app);
        assert_eq!(all.len(), LEAST_COPIES * alphas.len());
        let world = app.world_mut();
        assert!(all.iter().all(|e| world.entity(*e).contains::<ColliderBuilt>()));
        let converted = world.entity(all[0]).contains::<MeshMaterial3d<NosMaterial>>();
        assert_eq!(converted, ours);
        let shapes = world.query_filtered::<(), With<avian3d::prelude::Collider>>().iter(world).count() - 3; // the posts
        assert!(shapes == 0 || shapes == all.len(), "all or none");
        let solid = shapes > 0;
        assert_eq!(set.unwrap_or(world.get::<ModelCopies>(object).unwrap().0[0].is_solid_unless_set()), solid);
        solid
    }

    #[test]
    fn copies_are_solid_unless_all_cut_out() {
        let (opaque, cut_out, clear) = (AlphaMode::Opaque, AlphaMode::Mask(0.5), AlphaMode::Blend);
        for (what, alphas, size, solid) in [
            ("a step", &[opaque][..], Vec3::new(0.9, 0.2, 0.3), true),
            ("a floor block", &[opaque], Vec3::new(0.5, 0.2, 0.5), true),
            ("a small upright tile", &[opaque], Vec3::new(0.2, 0.2, 0.02), true),
            ("a post", &[opaque], Vec3::new(0.1, 1.5, 0.1), true),
            ("a pebble", &[opaque], Vec3::splat(0.05), true),
            ("a tree", &[opaque, cut_out], Vec3::new(2.0, 4.0, 2.0), true),
            ("a tree, leaves first", &[cut_out, opaque], Vec3::new(2.0, 4.0, 2.0), true),
            ("grass", &[cut_out], Vec3::new(0.8, 0.6, 0.8), false),
            ("tall reeds", &[cut_out], Vec3::new(0.5, 2.5, 0.5), false),
            ("a flat patch of flowers", &[cut_out, clear], Vec3::new(1.5, 0.05, 1.5), false),
            ("grass with Alpha straight into its material", &[clear], Vec3::new(0.8, 0.6, 0.8), false),
        ] {
            // Whatever becomes of the materials after: PS2 Materials on or off, a Look.
            for ours in [true, false] {
                assert_eq!(are_solid(alphas, size, data(), ours), solid, "{what}, PS2 Materials {ours}");
            }
            let mut faded = data();
            faded.look.tint = [1.0, 1.0, 1.0, 0.5];
            assert_eq!(are_solid(alphas, size, faded, true), solid, "{what}, made see-through");
            // And as set.
            let set = vec![CopySettings { mesh: "Grass".into(), solid: Some(!solid), ..default() }];
            assert_eq!(are_solid(alphas, size, LevelObjectData { copies: set, ..data() }, true), !solid, "{what}, set");
        }
    }

    #[test]
    fn solid_follows_its_setting() {
        let mut app = app();
        let object = model(&mut app, data(), Vec3::splat(0.4), &row());
        let mut edited = object_data(app.world().entity(object)).unwrap();
        for (set, solid) in [(Some(false), false), (Some(true), true), (None, true)] {
            edited.copies = set.map(|set| CopySettings { mesh: "Grass".into(), solid: Some(set), ..default() }).into_iter().collect();
            apply_object(app.world_mut(), object, &edited);
            app.update();
            let world = app.world_mut();
            assert!(world.query::<&ModelCopy>().iter(world).all(|copy| copy.solid == solid), "{set:?}");
        }
    }

    /// As anything that moves: with the room it's in now, not the one it was in
    /// when light was baked.
    #[test]
    fn copies_of_something_that_moves_are_lit_as_it_moves() {
        let mut app = app();
        crate::object_light::ObjectLightPlugin.build(&mut app);
        let shape = Shape::Cuboid { size: [20.0, 0.1, 20.0] };
        let roof = ObjectKind::Primitive { shape, color: [1.0; 4], texture: None, glow: false, glow_brightness: 1.0, vertex_color_is_lighting: true };
        let roof = LevelObjectData { static_geometry: true, ..LevelObjectData::new("Roof", Transform::from_xyz(0.0, 6.0, 0.0), roof) };
        spawn_object(app.world_mut(), &roof);
        let together: Vec<Vec3> = (0..LEAST_COPIES).map(|i| Vec3::X * i as f32 * 0.01).collect();
        let object = model(&mut app, LevelObjectData { static_geometry: false, ..data() }, Vec3::splat(0.4), &together);
        bake(&mut app);
        let light = |app: &mut App| {
            let tags: Vec<u32> = copies(app).iter().map(|e| app.world().get::<MeshTag>(*e).unwrap().0).collect();
            assert!(tags.iter().all(|tag| *tag == tags[0]), "one colour for all of it");
            lit(tags[0], Vec3::Y).x
        };
        let shade = light(&mut app);
        app.world_mut().get_mut::<Transform>(object).unwrap().translation.x = 70.0;
        for _ in 0..60 {
            app.update();
        }
        let sun = light(&mut app);
        assert!(shade < 0.3 && sun > 0.8, "{shade} under the roof, {sun} out of it");
    }

    #[test]
    fn settings_are_saved_only_when_set() {
        let plain = data();
        let text = ron::to_string(&plain).unwrap();
        assert!(!text.contains("copies") && !text.contains("hide_beyond"));
        assert_eq!(ron::from_str::<LevelObjectData>(&text).unwrap(), plain, "as levels were before");
        let mut set = plain.clone();
        set.hide_beyond = Some(25.0);
        let mut choices = CopyChoices::default();
        choices.set(CopySettings { mesh: "Pine".into(), solid: Some(false), ..default() });
        choices.set(CopySettings { mesh: "Grass".into(), hide: Some(default()), ..default() });
        choices.set(CopySettings { mesh: "Fern".into(), ..default() });
        set.copies = choices.0.clone();
        assert_eq!(set.copies.len(), 2, "the default isn't kept");
        let text = ron::to_string(&set).unwrap();
        assert!(!text.contains("together") && !text.contains("casts_shadow") && text.matches("solid").count() == 1, "{text}");
        assert_eq!(ron::from_str::<LevelObjectData>(&text).unwrap(), set);
    }

    #[test]
    fn parts_of_any_object_are_hidden_beyond_a_distance() {
        let mut app = app();
        let copied = model(&mut app, LevelObjectData { hide_beyond: Some(30.0), ..data() }, Vec3::splat(0.4), &row());
        let ranges = |app: &mut App| {
            let world = app.world_mut();
            world.query::<(&VisibilityRange, Has<ModelCopy>)>().iter(world).map(|(range, copy)| (range.end_margin.end, copy)).collect::<Vec<_>>()
        };
        assert_eq!(ranges(&mut app), [(30.0, false); 3], "the posts; copies have their own");
        let mut edited = object_data(app.world().entity(copied)).unwrap();
        assert_eq!(edited.hide_beyond, Some(30.0));
        // Seen from straight above in the editor, nothing is too far.
        let camera = app.world_mut().spawn((NosCamera, Projection::from(OrthographicProjection::default_3d()))).id();
        app.update();
        assert_eq!(ranges(&mut app), []);
        app.world_mut().entity_mut(camera).insert(Projection::default());
        app.update();
        assert_eq!(ranges(&mut app).len(), 3);
        edited.hide_beyond = None;
        apply_object(app.world_mut(), copied, &edited);
        app.update();
        assert_eq!(ranges(&mut app), []);
    }

    /// Copies can sway by themselves: their materials stay shared, both of a copy
    /// bend as one, and their baked light stays as it was.
    #[test]
    fn copies_sway_by_their_own_setting_and_keep_their_light() {
        let mut app = app();
        app.add_systems(PostUpdate, wind::hold_swaying.after(TransformSystem::TransformPropagate).after(bevy::render::view::VisibilitySystems::CalculateBounds));
        let places: Vec<Vec3> = (0..60).map(|i| Vec3::new(i as f32, 0.0, 0.0)).collect();
        let ours = [0, 1].map(|_| MeshMaterial3d(app.world_mut().resource_mut::<Assets<NosMaterial>>().add(NosMaterial::default())));
        let data = LevelObjectData::new("Meadow", Transform::IDENTITY, ObjectKind::Model { path: "none.glb".into(), animated: false, autoplay: None }).with_static();
        let object = model_with(&mut app, data, Vec3::new(1.0, 4.0, 1.0), &places, &ours);
        let bake = |app: &mut App| {
            app.world_mut().resource_mut::<BakeCountdown>().0 = Some(1);
            crate::testing::until_baked(app);
            // The copies' own light, worked out after.
            app.update();
            let mut parts = app.world_mut().query::<(&ModelCopy, &MeshTag)>();
            let mut tags: Vec<(Entity, u32)> = parts.iter(app.world()).map(|(copy, tag)| (copy.copy, tag.0)).collect();
            tags.sort();
            tags
        };
        let light = bake(&mut app);
        assert_eq!(light.len(), 120);

        let mut meadow = object_data(app.world().entity(object)).unwrap();
        let sway = Some(Sway { distance: 0.3, ..default() });
        meadow.copies = vec![CopySettings { mesh: "Grass".into(), sway, ..default() }];
        let written = ron::to_string(&meadow).unwrap();
        assert_eq!(ron::from_str::<LevelObjectData>(&written).unwrap(), meadow);
        assert!(apply_object(app.world_mut(), object, &meadow));
        assert!(bake(&mut app) == light, "lit as at rest");
        let mut parts = app.world_mut().query::<(Option<&ModelCopy>, &MeshMaterial3d<NosMaterial>, Has<Sways>, &Aabb)>();
        let mut materials = HashSet::new();
        for (copy, material, sways, bounds) in parts.iter(app.world()) {
            let surface = app.world().resource::<Assets<NosMaterial>>().get(&material.0).unwrap().sway;
            assert_eq!((sways, surface.is_some()), (copy.is_some(), copy.is_some()), "only the copies it's set for");
            if let Some(surface) = surface {
                assert!(surface.copies && (surface.height - 2.0).abs() < 1e-4 && bounds.half_extents.x > 0.75, "{surface:?}");
                materials.insert(material.0.id());
            }
        }
        assert_eq!(materials.len(), 2, "one for each of theirs");

        // Off again.
        meadow.copies.clear();
        assert!(apply_object(app.world_mut(), object, &meadow));
        (0..3).for_each(|_| app.update());
        let mut parts = app.world_mut().query::<(&ModelCopy, &MeshMaterial3d<NosMaterial>, Has<Sways>, &Aabb)>();
        for (_, material, sways, bounds) in parts.iter(app.world()) {
            assert!(ours.contains(material) && !sways && bounds.half_extents.x == 0.5, "as it was");
        }
    }
}
