//! Changing how an object looks without touching its files: colour, texture,
//! tiling, glow, textures blended over its own, swaying in the wind, leaves. Also rebuilds shapes when their size is edited.

use std::collections::BTreeMap;

use bevy::{
    ecs::query::QueryData,
    platform::collections::{HashMap, HashSet},
    math::{Affine3A, Vec3A},
    prelude::*,
    render::{mesh::MeshAabb, primitives::Aabb},
};
use serde::{Deserialize, Serialize};

use crate::{
    bake::{bake_vertex_lighting, BakeCountdown, LightBaked, StaticGeometry},
    copies::{CopyChoices, ModelCopies, ModelCopy},
    level::{primitive_material, LevelObject, ObjectKind, Shape},
    lightmap::Lightmapped,
    physics::{object_of, parts_of},
    render::{
        convert_gltf_materials,
        leaves::{crown_of, with_normals, InCrown, Leaves, LitAs, OtherNormals, SurfaceLeaves},
        texture_layers::{self, OwnMesh, SurfaceLayers, LAYERS, PAINTED_WEIGHTS},
        wind::{SurfaceSway, Sway, Sways},
        NosMaterial,
    },
};

pub struct LookPlugin;

/// Where objects' looks are given to their parts, their meshes made anew: what
/// shows a mesh made from one of those goes after.
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct LooksApplied;

impl Plugin for LookPlugin {
    fn build(&self, app: &mut App) {
        crate::material::build(app);
        // A model's parts get their look the frame their materials are made, and
        // a changed look has its layers the same frame: else they'd be gone for
        // a frame at each step of a drag.
        app.add_systems(
            Update,
            (rebuild_shapes, crate::material::fill_every_slot, crate::material::fill_slots, apply_looks.in_set(LooksApplied))
                .chain()
                .after(convert_gltf_materials)
                .before(texture_layers::build_layers)
                .before(bake_vertex_lighting),
        );
    }
}

/// Changes to the materials of an object and everything in it.
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Look {
    /// Multiplied with the colours it has, sRGB. Alpha below 1 is see-through.
    pub tint: [f32; 4],
    /// Instead of its own texture: a path in `assets/`.
    pub texture: Option<String>,
    /// How often the texture repeats, times what it already does.
    pub tiling: [f32; 2],
    /// Texture moves by itself, in textures per second: water, static, conveyor. Added to
    /// how its material moves.
    pub scroll: [f32; 2],
    /// Full brightness whatever the light.
    pub glow: bool,
    /// Times the brightness of what glows, a model's own glowing parts too, lit
    /// per pixel ([`NosMaterial::glow_brightness`]); not written at 1.
    #[serde(skip_serializing_if = "crate::level::is_one")]
    pub glow_brightness: f32,
    /// Textures blended over its own where they're painted in Blender.
    #[serde(skip_serializing_if = "TextureLayers::is_default")]
    pub layers: TextureLayers,
    /// How it sways in the level's wind ([`crate::render::wind`]); copies of one
    /// mesh can have their own ([`crate::copies::CopySettings::sway`]).
    #[serde(skip_serializing_if = "Sway::is_default")]
    pub sway: Sway,
    /// How its leaves, grass or other thin parts are lit and drawn
    /// ([`crate::render::leaves`]); copies of one mesh can have their own
    /// ([`crate::copies::CopySettings::leaves`]).
    #[serde(skip_serializing_if = "Leaves::is_default")]
    pub leaves: Leaves,
}

/// Textures blended over an object's own where red, green and blue are painted
/// on it in Blender: in the mesh's vertex colours (a Colour Attribute), or in a
/// mask. Where nothing is painted its own texture shows. Unreal: the layers of
/// a landscape material.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TextureLayers {
    #[serde(skip_serializing_if = "TextureLayer::is_default")]
    pub red: TextureLayer,
    #[serde(skip_serializing_if = "TextureLayer::is_default")]
    pub green: TextureLayer,
    #[serde(skip_serializing_if = "TextureLayer::is_default")]
    pub blue: TextureLayer,
    /// An image painted in red, green and blue, stretched once over the mesh's
    /// UV map; `None` reads the mesh's vertex colours.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mask: Option<String>,
}

/// One texture of [`TextureLayers`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TextureLayer {
    /// A path in `assets/`; `None` for no layer.
    pub texture: Option<String>,
    /// How often it repeats, times the mesh's own coordinates.
    pub tiling: [f32; 2],
}

impl Default for TextureLayer {
    fn default() -> Self {
        Self { texture: None, tiling: [1.0; 2] }
    }
}

impl TextureLayer {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

impl TextureLayers {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// The files it uses.
    pub(crate) fn files_mut(&mut self) -> impl Iterator<Item = &mut String> {
        [&mut self.red.texture, &mut self.green.texture, &mut self.blue.texture, &mut self.mask].into_iter().flatten()
    }

    /// As a material has them; `None` if none has a texture.
    fn surface(&self, server: &AssetServer) -> Option<SurfaceLayers> {
        let layers: [&TextureLayer; LAYERS] = [&self.red, &self.green, &self.blue];
        layers.iter().any(|layer| layer.texture.is_some()).then(|| SurfaceLayers {
            textures: layers.map(|layer| layer.texture.clone().map(|path| server.load(path))),
            tiling: layers.map(|layer| layer.tiling.into()),
            mask: self.mask.clone().map(|path| server.load(path)),
        })
    }
}

/// On an object whose [`TextureLayers`] can't be shown: why.
#[derive(Component, Clone, Debug, PartialEq)]
pub struct TextureLayersProblem(pub String);

/// On an object that should sway as it's painted, with nothing painted on it: it
/// stays still. `None` is the object itself, a name the copies of that mesh.
#[derive(Component, Clone, Debug, PartialEq)]
pub struct SwayProblem(pub Vec<Option<String>>);

impl SwayProblem {
    /// What's wrong with the object itself, or the copies of `mesh`.
    pub fn of(&self, mesh: Option<&str>) -> Option<&'static str> {
        self.0.iter().any(|of| of.as_deref() == mesh).then_some(NO_SWAY_PAINTED)
    }
}

impl Default for Look {
    fn default() -> Self {
        Self {
            tint: [1.0; 4],
            texture: None,
            tiling: [1.0; 2],
            scroll: [0.0; 2],
            glow: false,
            glow_brightness: 1.0,
            layers: default(),
            sway: default(),
            leaves: default(),
        }
    }
}

impl Look {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    fn apply(&self, material: &mut NosMaterial, server: &AssetServer) {
        let [r, g, b, a] = self.tint;
        let (own, tint) = (material.base_color.to_linear(), Color::srgba(r, g, b, a).to_linear());
        material.base_color =
            LinearRgba::new(own.red * tint.red, own.green * tint.green, own.blue * tint.blue, own.alpha * a).into();
        if a < 1.0 {
            material.alpha_mode = AlphaMode::Blend;
        }
        if let Some(texture) = &self.texture {
            material.texture = Some(server.load(texture.clone()));
        }
        material.tiling *= Vec2::from(self.tiling);
        material.scroll += Vec2::from(self.scroll);
        material.unlit |= self.glow;
        material.glow_brightness *= self.glow_brightness;
    }
}

/// What a mesh looked like before its object got a [`Look`].
#[derive(Component)]
pub(crate) struct OwnMaterial(pub(crate) Handle<NosMaterial>);

/// What's other about the mesh a part shows than about its [`OwnMesh`], besides
/// light baked into it. Not there: nothing.
#[derive(Component, Clone, Copy, Debug, Default, PartialEq)]
struct MeshChanges {
    /// Its painted colours are there for texture layers or swaying.
    painted: bool,
    normals: Option<OtherNormals>,
}

/// The shape a primitive's mesh was made from.
#[derive(Component)]
pub(crate) struct MadeOf(pub Shape);

/// Follows edits of a primitive's kind.
#[allow(clippy::type_complexity)]
fn rebuild_shapes(
    mut commands: Commands,
    mut changed: Query<
        (Entity, Ref<LevelObject>, &mut MadeOf, Option<&mut Look>, Has<StaticGeometry>),
        Changed<LevelObject>,
    >,
    server: Res<AssetServer>,
    mut images: ResMut<Assets<Image>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<NosMaterial>>,
    mut bake: ResMut<BakeCountdown>,
) {
    for (entity, object, mut made_of, look, is_static) in &mut changed {
        let ObjectKind::Primitive { shape, .. } = &object.0 else { continue };
        if object.is_added() {
            continue;
        }
        if let Some(material) = primitive_material(&object.0, Some(&server), &mut images) {
            let material = MeshMaterial3d(materials.add(material));
            commands.entity(entity).remove::<OwnMaterial>().insert(material);
        }
        if let Some(mut look) = look {
            look.set_changed();
        }
        if made_of.0 != *shape {
            made_of.0 = shape.clone();
            // The box around it is worked out again when it's gone.
            commands.entity(entity).remove::<(Aabb, OwnMesh, MeshChanges)>().insert(Mesh3d(meshes.add(shape.mesh())));
            if is_static {
                // Not while still dragging the size.
                bake.0 = Some(20);
            }
        }
    }
}

/// A part of an object, and how it's shown now.
#[derive(QueryData)]
struct Part {
    material: &'static MeshMaterial3d<NosMaterial>,
    own_material: Option<&'static OwnMaterial>,
    mesh: Option<&'static Mesh3d>,
    own_mesh: Option<&'static OwnMesh>,
    changes: Option<&'static MeshChanges>,
    baked: Has<LightBaked>,
    /// Showing its lightmap: a copy of its mesh made for that.
    lightmapped: Option<&'static Lightmapped>,
    copy: Option<&'static ModelCopy>,
    sways: Has<Sways>,
    in_crown: Has<InCrown>,
}

impl PartItem<'_> {
    fn own_material(&self) -> &Handle<NosMaterial> {
        self.own_material.map_or(&self.material.0, |own| &own.0)
    }

    /// The mesh it shows, but the one it had where it shows its lightmap's copy
    /// ([`Lightmapped::original_of`]): what a look is made from.
    fn shown_mesh(&self) -> Option<Handle<Mesh>> {
        let shown = &self.mesh?.0;
        Some(self.lightmapped.map_or_else(|| shown.clone(), |lightmapped| lightmapped.original_of(shown)))
    }
}

/// What's set for copies of one mesh of a model instead of for the whole object.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct OfCopies {
    sway: Option<Sway>,
    leaves: Option<Leaves>,
}

#[allow(clippy::type_complexity, clippy::too_many_arguments)]
fn apply_looks(
    mut commands: Commands,
    changed: Query<Entity, Changed<Look>>,
    mut removed: RemovedComponents<Look>,
    new_meshes: Query<Entity, Added<MeshMaterial3d<NosMaterial>>>,
    looks: Query<&Look>,
    (choices, new_choices, mut gone_choices): (Query<(&CopyChoices, &ModelCopies)>, Query<Entity, Or<(Changed<CopyChoices>, Changed<ModelCopies>)>>, RemovedComponents<CopyChoices>),
    (children, parents, places, objects): (Query<&Children>, Query<&ChildOf>, Query<&Transform>, Query<(), With<LevelObject>>),
    parts: Query<Part>,
    (problems, sway_problems): (Query<&TextureLayersProblem>, Query<&SwayProblem>),
    names: Query<&Name>,
    mut materials: ResMut<Assets<NosMaterial>>,
    mut meshes: ResMut<Assets<Mesh>>,
    server: Res<AssetServer>,
    mut bake: ResMut<BakeCountdown>,
    mut copies_set: Local<HashMap<Entity, Vec<OfCopies>>>,
) {
    let mut roots: HashSet<Entity> = changed.iter().chain(removed.read()).collect();
    // What's set for the copies of each mesh, if anything is.
    let set_for_copies = |root: Entity| -> Vec<OfCopies> {
        let Ok((choices, found)) = choices.get(root) else { return Vec::new() };
        let set = found.0.iter().map(|kind| choices.of(&kind.mesh)).map(|set| OfCopies { sway: set.sway, leaves: set.leaves });
        let set: Vec<OfCopies> = set.collect();
        if set.iter().any(|set| *set != OfCopies::default()) { set } else { Vec::new() }
    };
    for root in new_choices.iter().chain(gone_choices.read()) {
        // Not for another setting of theirs.
        if copies_set.get(&root).map_or(&[] as &[_], Vec::as_slice) != set_for_copies(root) {
            roots.insert(root);
        }
    }
    // (Something attached to another has its own look.)
    let of = |part: Entity| object_of(part, |e| parents.get(e).ok().map(ChildOf::parent), |e| objects.contains(e));
    let of_new = new_meshes.iter().map(of);
    roots.extend(of_new.filter(|root| looks.contains(*root) || !set_for_copies(*root).is_empty()));
    let plain = Look::default();
    for root in roots {
        let look = looks.get(root).ok();
        let layers = look.and_then(|look| look.layers.surface(&server));
        let by_paint = layers.as_ref().is_some_and(|layers| layers.mask.is_none());
        let set_for_copies = set_for_copies(root);
        let set_for = |part: &PartItem| part.copy.and_then(|copy| set_for_copies.get(copy.kind)).copied().unwrap_or_default();
        let leaves_of = |part: &PartItem| set_for(part).leaves.or(look.map(|look| look.leaves)).unwrap_or_default();
        // Only what's cut out, not what's see-through: leaves and blades are.
        let is_cut_out = |part: &PartItem, materials: &Assets<NosMaterial>| {
            materials.get(part.own_material()).is_some_and(|material| matches!(material.alpha_mode, AlphaMode::Mask(_)))
        };
        // Copies without leaves of their own are parts of the object, as leaves linked
        // all over a tree are: in its crown, which the shader works out (they're one
        // mesh drawn together). Else a crown is a Blender object's: a node's parts.
        let in_object_crown = |part: &PartItem| part.copy.is_some() && set_for(part).leaves.is_none();
        let crown_space = |part: Entity| if part == root { root } else { parents.get(part).map_or(root, ChildOf::parent) };
        let own = parts_of(root, |e| children.get(e).map(|c| c.to_vec()).unwrap_or_default(), |e| objects.contains(e));
        let all: Vec<Entity> = own.into_iter().filter(|part| parts.contains(*part)).collect();
        // Which of what's set as one (the object, or copies with leaves of their own)
        // has cut-out parts: only those are lit as something else then. And up, as
        // copies of a mesh have it on average: they share one mesh.
        let mut has_cut_outs: HashSet<Option<usize>> = HashSet::default();
        let mut up_of_copies: HashMap<AssetId<Mesh>, Vec3> = HashMap::default();
        let set_as_one = |part: &PartItem| part.copy.filter(|_| set_for(part).leaves.is_some()).map(|copy| copy.kind);
        for part in &all {
            let Ok(now) = parts.get(*part) else { continue };
            let lit_as = leaves_of(&now).lit_as;
            if lit_as != LitAs::Itself && is_cut_out(&now, &materials) {
                has_cut_outs.insert(set_as_one(&now));
            }
            if let Some(mesh) = now.shown_mesh().filter(|_| lit_as == LitAs::Ground && now.copy.is_some()) {
                *up_of_copies.entry(mesh.id()).or_default() += up_in(*part, root, &parents, &places);
            }
        }
        // Which parts are lit as something else: of what's set as one, only those cut
        // out if it has any.
        let follows = |part: &PartItem, materials: &Assets<NosMaterial>| {
            leaves_of(part).lit_as != LitAs::Itself && (is_cut_out(part, materials) || !has_cut_outs.contains(&set_as_one(part)))
        };
        // The box around each crown, in its own space: an object's (`true`, for the
        // shader) or a node's.
        let mut crowns: HashMap<(Entity, bool), (Vec3, Vec3)> = HashMap::default();
        let mut boxes: HashMap<AssetId<Mesh>, Option<Aabb>> = HashMap::default();
        for part in &all {
            let Ok(now) = parts.get(*part) else { continue };
            if leaves_of(&now).lit_as != LitAs::Crown || !follows(&now, &materials) {
                continue;
            }
            let shown = now.shown_mesh();
            let Some(mesh) = now.own_mesh.map(|own| &own.0).or(shown.as_ref()) else { continue };
            let Some(bounds) = *boxes.entry(mesh.id()).or_insert_with(|| meshes.get(mesh).and_then(Mesh::compute_aabb)) else { continue };
            let shader = in_object_crown(&now);
            let space = if shader { root } else { crown_space(*part) };
            let to_space = to_space_of(*part, space, &parents, &places);
            let (low, high) = (Vec3::from(bounds.min()), Vec3::from(bounds.max()));
            let crown = crowns.entry((space, shader)).or_insert((Vec3::INFINITY, Vec3::NEG_INFINITY));
            for corner in 0..8 {
                let corner = Vec3::select(BVec3::new(corner & 1 != 0, corner & 2 != 0, corner & 4 != 0), high, low);
                let at = to_space.transform_point3(corner);
                *crown = (crown.0.min(at), crown.1.max(at));
            }
        }
        let (mut meshes_seen, mut layered) = (0, 0);
        // What should sway as painted, and whether any of it is.
        let mut painted_sway: BTreeMap<Option<usize>, bool> = BTreeMap::new();
        // Copies of a mesh keep one mesh and one material together.
        let mut of_copies: HashMap<_, (Option<Handle<NosMaterial>>, Option<ShownMesh>, Option<Sway>)> = HashMap::default();
        for part in all {
            let Ok(now) = parts.get(part) else { continue };
            let own = now.own_material().clone();
            let in_crown = (leaves_of(&now).lit_as == LitAs::Crown && in_object_crown(&now) && follows(&now, &materials))
                .then(|| crowns.get(&(root, true)))
                .flatten()
                .map(|(low, high)| InCrown { object: root, to_crown: crown_of(*low, *high) });
            set_crown(&mut commands, part, in_crown, now.in_crown);
            // Copies are held at their own origins only if that's set for them: else
            // they're parts of the object, as leaves linked all over a tree are.
            let own_sway = set_for(&now).sway;
            let held_as = now.copy.filter(|_| own_sway.is_some()).map(|copy| copy.kind);
            let sway = own_sway.or(look.map(|look| look.sway)).filter(Sway::is_on);
            let key = now.shown_mesh().filter(|_| now.copy.is_some()).map(|mesh| (own.id(), mesh.id()));
            if let Some((material, mesh, sway)) = key.and_then(|key| of_copies.get(&key)) {
                show_material(&mut commands, part, material.clone(), own, now.own_material.is_some());
                if let Some(mesh) = mesh {
                    mesh.clone().show(&mut commands, part);
                }
                set_swaying(&mut commands, part, *sway, root, held_as, now.sways);
                continue;
            }
            let leaves = leaves_of(&now);
            let changes_nothing = look.is_none() && sway.is_none() && leaves.is_default();
            let Some(mut material) = materials.get(&own).cloned() else { continue };
            let normals = match leaves.lit_as {
                _ if !follows(&now, &materials) => None,
                LitAs::Itself => None,
                LitAs::Crown if in_object_crown(&now) => None,
                LitAs::Crown => {
                    let space = crown_space(part);
                    let to_space = to_space_of(part, space, &parents, &places);
                    crowns.get(&(space, false)).map(|(low, high)| OtherNormals::Outwards(crown_of(*low, *high) * to_space))
                }
                LitAs::Ground => {
                    let of_copies = now.copy.and(now.shown_mesh()).and_then(|mesh| up_of_copies.get(&mesh.id())).copied();
                    Some(OtherNormals::All(of_copies.unwrap_or_else(|| up_in(part, root, &parents, &places)).normalize_or(Vec3::Y)))
                }
            };
            let sways_by_paint = sway.is_some_and(|sway| sway.painted);
            let mut layers_painted = false;
            let mut sway_painted = false;
            let mut shown = None;
            if let Some(mesh) = now.shown_mesh() {
                // As it came: unless noted otherwise, what's shown.
                let own_mesh = now.own_mesh.map_or(&mesh, |own| &own.0);
                if let Some(own_mesh) = meshes.get(own_mesh).filter(|_| by_paint || sways_by_paint) {
                    layers_painted = by_paint && texture_layers::painted_weights(own_mesh).is_some();
                    sway_painted = sways_by_paint && texture_layers::has_colors(own_mesh);
                }
                let changes = MeshChanges { painted: layers_painted || sway_painted, normals };
                let before = now.changes.copied().unwrap_or_default();
                if changes != before {
                    shown = show_changed_mesh(&mut meshes, &now, changes);
                    if let Some(shown) = &shown {
                        shown.clone().show(&mut commands, part);
                    }
                    // Baked light was worked out by the normals it had.
                    if now.baked && changes.normals != before.normals {
                        bake.0 = Some(20);
                    }
                }
            }
            if changes_nothing {
                show_material(&mut commands, part, None, own, now.own_material.is_some());
                set_swaying(&mut commands, part, None, root, held_as, now.sways);
                if let Some(key) = key {
                    of_copies.insert(key, (None, shown, None));
                }
                continue;
            }
            look.unwrap_or(&plain).apply(&mut material, &server);
            meshes_seen += 1;
            if sways_by_paint {
                *painted_sway.entry(held_as).or_default() |= sway_painted;
            }
            // A part nothing is painted on stays still.
            let sway = sway.filter(|_| !sways_by_paint || sway_painted);
            material.sway = sway.map(|sway| SurfaceSway::new(sway, held_as.is_some()));
            set_swaying(&mut commands, part, sway, root, held_as, now.sways);
            let crown = in_crown.is_some();
            material.leaves = SurfaceLeaves { both_sides: leaves.both_sides || material.leaves.both_sides, other_normals: normals.is_some() || crown, crown };
            if leaves.full_far_away && matches!(material.alpha_mode, AlphaMode::Mask(_)) {
                material.full_texture_of.clone_from(&material.texture);
            }
            if layers.is_some() && (!by_paint || layers_painted) {
                layered += 1;
                material.layers.clone_from(&layers);
            }
            let material = materials.add(material);
            if let Some(key) = key {
                of_copies.insert(key, (Some(material.clone()), shown, sway));
            }
            show_material(&mut commands, part, Some(material), own, true);
        }
        if layers.is_some() && meshes_seen > 0 && layered == 0 {
            if !problems.contains(root) {
                let name = names.get(root).map_or("An object", Name::as_str);
                warn!("{name}: its texture layers can't be shown: {NOTHING_PAINTED}");
            }
            commands.entity(root).insert(TextureLayersProblem(NOTHING_PAINTED.into()));
        } else if problems.contains(root) {
            commands.entity(root).remove::<TextureLayersProblem>();
        }
        let of_kind = |kind: usize| choices.get(root).ok().and_then(|(_, found)| Some(found.0.get(kind)?.mesh.clone()));
        let unpainted: Vec<Option<String>> =
            painted_sway.into_iter().filter(|(_, painted)| !painted).map(|(kind, _)| kind.and_then(of_kind)).collect();
        if unpainted.is_empty() {
            if sway_problems.contains(root) {
                commands.entity(root).remove::<SwayProblem>();
            }
        } else if sway_problems.get(root).map(|problem| &problem.0) != Ok(&unpainted) {
            let name = names.get(root).map_or("An object", Name::as_str);
            warn!("{name}: it doesn't sway as painted: {NO_SWAY_PAINTED}");
            commands.entity(root).insert(SwayProblem(unpainted));
        }
        copies_set.remove(&root);
        if !set_for_copies.is_empty() {
            copies_set.insert(root, set_for_copies);
        }
    }
    copies_set.retain(|root, _| choices.contains(*root));
}

/// Up, of the object `root`, as normals of its part `part` have it in their mesh's own
/// space. Normals go the other way round: by the transpose.
fn up_in(part: Entity, root: Entity, parents: &Query<&ChildOf>, places: &Query<&Transform>) -> Vec3 {
    (to_space_of(part, root, parents, places).matrix3.transpose() * Vec3A::Y).normalize_or(Vec3A::Y).into()
}

/// From the space of `part`'s mesh to that of `space`, one of its parents (or itself).
fn to_space_of(part: Entity, space: Entity, parents: &Query<&ChildOf>, places: &Query<&Transform>) -> Affine3A {
    let within = std::iter::once(part).chain(parents.iter_ancestors(part)).take_while(|entity| *entity != space);
    within.fold(Affine3A::IDENTITY, |to_space, entity| places.get(entity).map_or(to_space, |at| at.compute_affine() * to_space))
}

/// Notes on a part that its normals point out of its object's crown, or that they no
/// longer do.
fn set_crown(commands: &mut Commands, part: Entity, crown: Option<InCrown>, had: bool) {
    match crown {
        Some(crown) => drop(commands.entity(part).insert(crown)),
        None if had => drop(commands.entity(part).remove::<InCrown>()),
        None => {}
    }
}

/// Gives a part a material, or with `None` its own back.
fn show_material(commands: &mut Commands, part: Entity, material: Option<Handle<NosMaterial>>, own: Handle<NosMaterial>, has_look: bool) {
    match material {
        Some(material) => drop(commands.entity(part).insert((MeshMaterial3d(material), OwnMaterial(own)))),
        None if has_look => drop(commands.entity(part).remove::<OwnMaterial>().insert(MeshMaterial3d(own))),
        None => {}
    }
}

/// Notes on a part that it sways, and as part of what; or that it no longer does.
fn set_swaying(commands: &mut Commands, part: Entity, sway: Option<Sway>, object: Entity, kind: Option<usize>, swayed: bool) {
    match sway {
        Some(sway) => drop(commands.entity(part).insert(Sways::new(sway, object, kind))),
        None if swayed => drop(commands.entity(part).remove::<Sways>()),
        None => {}
    }
}

const NOTHING_PAINTED: &str = "no colours are painted on it, or they weren't exported, so only its own texture shows. In Blender, \
    paint a Color Attribute on the mesh and export it again with Export All Vertex Colors on (it is unless it was turned off), \
    or choose a Mask here";

const NO_SWAY_PAINTED: &str = "no colours are painted on it, or they weren't exported, so it stays still. In Blender, paint a \
    Color Attribute on the mesh, black where it's held and white where it moves, and export it again with Export All Vertex \
    Colors on (it is unless it was turned off), or turn As painted off here";

/// A mesh made for a part, and the one it's made from.
#[derive(Clone)]
struct ShownMesh {
    mesh: Handle<Mesh>,
    /// `None`: `mesh` is as it came.
    own: Option<Handle<Mesh>>,
    changes: MeshChanges,
}

impl ShownMesh {
    fn show(self, commands: &mut Commands, part: Entity) {
        let mut part = commands.entity(part);
        part.insert((Mesh3d(self.mesh), self.changes));
        match self.own {
            Some(own) => part.insert(OwnMesh(own)),
            None => part.remove::<(OwnMesh, MeshChanges)>(),
        };
    }
}

/// The mesh a part shows with these changes made to it as it came, keeping light
/// that's baked into it.
fn show_changed_mesh(meshes: &mut Assets<Mesh>, part: &PartItem, changes: MeshChanges) -> Option<ShownMesh> {
    let shown = &part.shown_mesh()?;
    let own_handle = part.own_mesh.map_or(shown, |own| &own.0).clone();
    let own = meshes.get(&own_handle)?;
    if !part.baked && changes == MeshChanges::default() && (part.copy.is_none() || !texture_layers::has_colors(own)) {
        return Some(ShownMesh { mesh: own_handle, own: None, changes });
    }
    // Baking may have turned its triangles too.
    let mut mesh = if part.baked { meshes.get(shown)? } else { own }.clone();
    // Colours that aren't light: of copies they'd be taken for it.
    if !part.baked && (changes.painted || part.copy.is_some()) {
        mesh.remove_attribute(Mesh::ATTRIBUTE_COLOR);
        mesh.remove_attribute(texture_layers::SECOND_COLORS);
    }
    mesh.remove_attribute(PAINTED_WEIGHTS);
    if let Some(weights) = texture_layers::colors(own).filter(|_| changes.painted) {
        mesh.insert_attribute(PAINTED_WEIGHTS, weights);
    }
    for attribute in [Mesh::ATTRIBUTE_NORMAL, Mesh::ATTRIBUTE_TANGENT] {
        match own.attribute(attribute.id) {
            Some(values) => mesh.insert_attribute(attribute, values.clone()),
            None => drop(mesh.remove_attribute(attribute.id)),
        }
    }
    if let Some(normals) = changes.normals {
        with_normals(&mut mesh, normals);
    }
    Some(ShownMesh { mesh: meshes.add(mesh), own: Some(own_handle), changes })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        level::{apply_object, object_data},
        render::NosRenderSettings,
        testing::{solid, test_app_with},
    };

    #[test]
    fn looks_change_and_come_off_again() {
        let mut app = test_app_with(60.0, LookPlugin);
        app.init_resource::<BakeCountdown>();
        let plain = solid(Shape::Cuboid { size: [1.0; 3] }, Transform::IDENTITY);
        let id = crate::level::spawn_object(app.world_mut(), &plain);
        let color = |app: &App| {
            let handle = &app.world().get::<MeshMaterial3d<NosMaterial>>(id).unwrap().0;
            app.world().resource::<Assets<NosMaterial>>().get(handle).unwrap().clone()
        };
        app.update();
        assert_eq!(color(&app).base_color.to_srgba().red, 1.0);

        let mut red = plain.clone();
        red.look = Look { tint: [0.5, 1.0, 1.0, 0.5], tiling: [2.0, 3.0], ..default() };
        // Twice: it must not be applied on top of itself.
        for tint in [0.2, 0.5] {
            red.look.tint[0] = tint;
            assert!(apply_object(app.world_mut(), id, &red));
            app.update();
            app.update();
        }
        let now = color(&app);
        assert!((now.base_color.to_srgba().red - 0.5).abs() < 0.01);
        assert_eq!((now.alpha_mode, now.tiling), (AlphaMode::Blend, Vec2::new(2.0, 3.0)));
        assert_eq!(object_data(app.world().entity(id)).unwrap(), red);

        // How bright it glows: on top of the object's own, written only when set.
        assert!(!ron::to_string(&red.look).unwrap().contains("glow_brightness"));
        assert!(!ron::to_string(&red.kind).unwrap().contains("glow_brightness"));
        red.look.glow_brightness = 4.0;
        if let ObjectKind::Primitive { glow, glow_brightness, .. } = &mut red.kind {
            (*glow, *glow_brightness) = (true, 2.0);
        }
        assert!(apply_object(app.world_mut(), id, &red));
        app.update();
        app.update();
        assert_eq!((color(&app).unlit, color(&app).glow_brightness), (true, 8.0));
        let written = ron::to_string(&red).unwrap();
        assert_eq!(ron::from_str::<crate::level::LevelObjectData>(&written).unwrap(), red);

        // A new size and colour, keeping the look.
        if let ObjectKind::Primitive { shape, color, .. } = &mut red.kind {
            *shape = Shape::Cuboid { size: [1.0, 4.0, 1.0] };
            *color = [0.0, 1.0, 0.0, 1.0];
        }
        let old = app.world().get::<Mesh3d>(id).unwrap().0.id();
        assert!(apply_object(app.world_mut(), id, &red));
        app.update();
        app.update();
        assert_ne!(app.world().get::<Mesh3d>(id).unwrap().0.id(), old);
        let now = color(&app);
        assert_eq!((now.base_color.to_srgba().red, now.tiling.y), (0.0, 3.0));

        assert!(apply_object(app.world_mut(), id, &plain));
        app.update();
        app.update();
        assert_eq!(color(&app).alpha_mode, AlphaMode::Opaque);
        assert_eq!(color(&app).base_color.to_srgba().red, 1.0);
    }

    #[test]
    fn a_look_changed_on_an_object_showing_its_lightmap_is_made_from_the_mesh_it_had() {
        use crate::{
            lightmap::{BakeLightmapsRequest, LightmapPlugin},
            render::{lighting::{ActiveLightingMethod, LightingMethod}, LightMobility, NosPointLight, OnLightmap},
        };
        let mut app = test_app_with(60.0, (LookPlugin, LightmapPlugin));
        app.init_resource::<BakeCountdown>();
        app.insert_resource(ActiveLightingMethod(LightingMethod::PerPixel));
        let mut plain = solid(Shape::Cuboid { size: [1.0; 3] }, Transform::IDENTITY);
        plain.static_geometry = true;
        let id = crate::level::spawn_object(app.world_mut(), &plain);
        app.world_mut().spawn((NosPointLight { mode: LightMobility::Baked, ..default() }, Transform::from_xyz(0.0, 2.0, 0.5)));
        app.update();
        let had = app.world().get::<Mesh3d>(id).unwrap().0.clone();
        app.world_mut().send_event(BakeLightmapsRequest);
        app.update();
        app.update();
        assert!(app.world().get::<OnLightmap>(id).is_some());
        let mesh = |app: &App| {
            let shown = &app.world().get::<Mesh3d>(id).unwrap().0;
            app.world().resource::<Assets<Mesh>>().get(shown).unwrap().clone()
        };
        let corners = app.world().resource::<Assets<Mesh>>().get(&had).unwrap().count_vertices();

        // Lit as the ground: made from the mesh it had, so still its lightmap's shape.
        let mut grass = plain.clone();
        grass.look.leaves = Leaves { lit_as: LitAs::Ground, ..default() };
        assert!(apply_object(app.world_mut(), id, &grass));
        app.update();
        app.update();
        assert!(app.world().get::<OnLightmap>(id).is_some(), "still shows its lightmap");
        let own = &app.world().get::<OwnMesh>(id).unwrap().0;
        assert_eq!(own, &had, "as it came: not the lightmap's copy");

        // Lit per vertex: the look's mesh, its corners shared as they came, no lightmap UVs.
        app.world_mut().resource_mut::<ActiveLightingMethod>().0 = LightingMethod::PerVertex;
        app.update();
        let shown = mesh(&app);
        assert_eq!(shown.count_vertices(), corners);
        assert!(shown.attribute(Mesh::ATTRIBUTE_UV_1).is_none());
        let Some(bevy::render::mesh::VertexAttributeValues::Float32x3(normals)) = shown.attribute(Mesh::ATTRIBUTE_NORMAL) else { panic!() };
        assert!(normals.iter().all(|n| Vec3::from(*n) == Vec3::Y), "the look's normals");
    }

    #[test]
    fn leaves_light_and_backs_change_and_come_off_again() {
        let mut app = test_app_with(60.0, LookPlugin);
        app.init_resource::<BakeCountdown>();
        let plain = solid(Shape::Cuboid { size: [1.0; 3] }, Transform::IDENTITY);
        let id = crate::level::spawn_object(app.world_mut(), &plain);
        app.update();
        let shown = |app: &App| {
            let world = app.world();
            let material = world.resource::<Assets<NosMaterial>>().get(&world.get::<MeshMaterial3d<NosMaterial>>(id).unwrap().0).unwrap();
            let mesh = world.resource::<Assets<Mesh>>().get(&world.get::<Mesh3d>(id).unwrap().0).unwrap();
            let Some(bevy::render::mesh::VertexAttributeValues::Float32x3(normals)) = mesh.attribute(Mesh::ATTRIBUTE_NORMAL) else { panic!() };
            (material.leaves, normals.iter().map(|n| Vec3::from(*n)).collect::<Vec<_>>())
        };
        let (leaves, own_normals) = shown(&app);
        assert_eq!(leaves, SurfaceLeaves::default());
        assert!(own_normals.iter().any(|n| *n == Vec3::X));

        // Lit as the ground, both sides: nothing of it cut out, so all of it, and its
        // light baked anew.
        app.world_mut().entity_mut(id).insert(LightBaked);
        let mut grass = plain.clone();
        grass.look.leaves = Leaves { lit_as: LitAs::Ground, both_sides: true, ..default() };
        app.world_mut().resource_mut::<BakeCountdown>().0 = None;
        assert!(apply_object(app.world_mut(), id, &grass));
        app.update();
        app.update();
        let (leaves, normals) = shown(&app);
        assert_eq!(leaves, SurfaceLeaves { both_sides: true, other_normals: true, crown: false });
        assert!(normals.iter().all(|n| *n == Vec3::Y), "{normals:?}");
        assert!(app.world().resource::<BakeCountdown>().0.is_some(), "baked anew");

        // A round crown, then back as it came.
        grass.look.leaves.lit_as = LitAs::Crown;
        assert!(apply_object(app.world_mut(), id, &grass));
        app.update();
        app.update();
        let (_, normals) = shown(&app);
        // (Unit-long, its own on no face, downwards on the bottom.)
        let outwards = normals.iter().all(|n| n.is_normalized()) && normals.iter().any(|n| n.y < -0.5);
        assert!(outwards && normals.len() == own_normals.len() && normals != own_normals, "{normals:?}");
        assert!(apply_object(app.world_mut(), id, &plain));
        app.update();
        app.update();
        assert_eq!(shown(&app), (SurfaceLeaves::default(), own_normals));
    }

    /// A Blender object with leaves of two materials: one crown.
    #[test]
    fn an_objects_parts_are_one_crown() {
        let mut app = test_app_with(60.0, LookPlugin);
        app.init_resource::<BakeCountdown>();
        let world = app.world_mut();
        let cube = world.resource_mut::<Assets<Mesh>>().add(Cuboid::from_size(Vec3::ONE));
        let cut_out = NosMaterial { alpha_mode: AlphaMode::Mask(0.5), ..default() };
        let look = Look { leaves: Leaves { lit_as: LitAs::Crown, ..default() }, ..default() };
        let root = world.spawn((Transform::default(), look)).id();
        let node = world.spawn((ChildOf(root), Transform::from_xyz(0.0, 5.0, 0.0))).id();
        let parts = [-1.0, 1.0].map(|x| {
            let material = world.resource_mut::<Assets<NosMaterial>>().add(cut_out.clone());
            world.spawn((ChildOf(node), Mesh3d(cube.clone()), MeshMaterial3d(material), Transform::from_xyz(x, 0.0, 0.0))).id()
        });
        app.update();
        app.update();
        for (part, side) in parts.into_iter().zip([-1.0, 1.0]) {
            let mesh = &app.world().get::<Mesh3d>(part).unwrap().0;
            let mesh = app.world().resource::<Assets<Mesh>>().get(mesh).unwrap();
            let Some(bevy::render::mesh::VertexAttributeValues::Float32x3(normals)) = mesh.attribute(Mesh::ATTRIBUTE_NORMAL) else { panic!() };
            assert!(normals.iter().all(|n| n[0] * side > 0.0), "out of the middle of both: {normals:?}");
        }
    }

    fn grass_and_dirt() -> Look {
        let dirt = TextureLayer { texture: Some("dirt.png".into()), tiling: [4.0, 8.0] };
        Look { layers: TextureLayers { red: dirt, ..default() }, ..default() }
    }

    #[test]
    fn texture_layers_are_saved_only_when_set() {
        assert!(!ron::to_string(&Look { glow: true, ..default() }).unwrap().contains("layers"));
        let mut look = grass_and_dirt();
        let written = ron::to_string(&look).unwrap();
        assert!(written.contains("red") && !written.contains("green") && !written.contains("mask"), "{written}");
        assert_eq!(ron::from_str::<Look>(&written).unwrap(), look);
        assert!(!look.is_default());
        look.layers.mask = Some("paths.png".into());
        assert_eq!(look.layers.files_mut().map(|f| f.clone()).collect::<Vec<_>>(), ["dirt.png", "paths.png"], "renamed with the files");
        let mut object = solid(Shape::Cuboid { size: [1.0; 3] }, Transform::IDENTITY);
        object.look = look;
        assert!(object.asset_paths_mut().iter().any(|p| *p == "paths.png"));
    }

    /// The layers are there in the frame a look changes, whether its part has
    /// its material already or comes from a model just now.
    #[test]
    fn layers_are_there_the_frame_a_look_changes() {
        let mut app = test_app_with(60.0, |app: &mut App| {
            app.init_asset::<StandardMaterial>()
                .insert_resource(NosRenderSettings::default())
                .init_resource::<BakeCountdown>()
                .add_systems(Update, convert_gltf_materials)
                .add_plugins(LookPlugin);
            crate::render::mipmap::prepare_for_tests(app);
        });
        let dirt = app.world().resource::<AssetServer>().load::<Image>("dirt.png");
        app.world_mut().resource_mut::<Assets<Image>>().insert(&dirt, Image::default());
        (0..2).for_each(|_| app.update()); // it's loaded and prepared
        let mut painted = Mesh::from(Cuboid::from_length(1.0));
        painted.insert_attribute(Mesh::ATTRIBUTE_COLOR, vec![[1.0f32, 0.0, 0.0, 1.0]; 24]);
        let mesh = Mesh3d(app.world_mut().resource_mut::<Assets<Mesh>>().add(painted));
        let standard = app.world_mut().resource_mut::<Assets<StandardMaterial>>().add(StandardMaterial::default());
        let root = app.world_mut().spawn(grass_and_dirt()).id();
        let part = app.world_mut().spawn((mesh, MeshMaterial3d(standard), ChildOf(root))).id();
        for tiling in [4.0, 5.0, 6.0] {
            app.world_mut().get_mut::<Look>(root).unwrap().layers.red.tiling[0] = tiling;
            app.update();
            let material = &app.world().get::<MeshMaterial3d<NosMaterial>>(part).expect("its material").0;
            let material = app.world().resource::<Assets<NosMaterial>>().get(material).unwrap();
            assert_eq!(material.layers.as_ref().unwrap().tiling[0].x, tiling);
            assert!(material.layer_textures.is_some(), "a frame without layers at {tiling}");
        }
    }

    /// A model's part with painted colours, whichever way round its light is
    /// baked and its layers are chosen.
    #[test]
    fn painted_colours_and_baked_light_are_kept_apart() {
        use bevy::render::mesh::VertexAttributeValues as Values;
        let mut app = test_app_with(60.0, LookPlugin);
        app.init_resource::<BakeCountdown>();
        let mut painted = Mesh::from(Cuboid::from_length(1.0));
        painted.insert_attribute(Mesh::ATTRIBUTE_COLOR, vec![[1.0f32, 0.0, 0.0, 1.0]; 24]);
        let handle = app.world_mut().resource_mut::<Assets<Mesh>>().add(painted);
        let material = app.world_mut().resource_mut::<Assets<NosMaterial>>().add(NosMaterial::default());
        let part = |app: &mut App, root: Entity| {
            app.world_mut().spawn((Mesh3d(handle.clone()), MeshMaterial3d(material.clone()), ChildOf(root))).id()
        };
        let shown = |app: &App, part: Entity| {
            let mesh = app.world().resource::<Assets<Mesh>>().get(&app.world().get::<Mesh3d>(part).unwrap().0).unwrap();
            let light = match mesh.attribute(Mesh::ATTRIBUTE_COLOR) {
                Some(Values::Float32x4(colors)) => Some(colors[0][0]),
                _ => None,
            };
            let red = match mesh.attribute(PAINTED_WEIGHTS) {
                Some(Values::Unorm8x4(weights)) => Some(weights[0][0]),
                _ => None,
            };
            let material = &app.world().get::<MeshMaterial3d<NosMaterial>>(part).unwrap().0;
            let layers = app.world().resource::<Assets<NosMaterial>>().get(material).unwrap().layers.clone();
            (light, red, layers.is_some())
        };
        // As the baker does: a copy with light for colours.
        let bake = |app: &mut App, part: Entity| {
            let world = app.world_mut();
            let now = world.get::<Mesh3d>(part).unwrap().0.clone();
            let mut mesh = world.resource::<Assets<Mesh>>().get(&now).unwrap().clone();
            let own = texture_layers::painted_weights(&mesh).is_some();
            mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, vec![[0.25f32; 4]; 24]);
            let copy = world.resource_mut::<Assets<Mesh>>().add(mesh);
            world.entity_mut(part).insert((Mesh3d(copy), LightBaked));
            if own {
                world.entity_mut(part).insert(OwnMesh(now));
            }
        };

        let root = app.world_mut().spawn(grass_and_dirt()).id();
        let first = part(&mut app, root);
        app.update();
        assert_eq!(shown(&app, first), (None, Some(255), true), "not taken for light");
        app.world_mut().entity_mut(root).remove::<Look>();
        app.update();
        assert_eq!(shown(&app, first), (Some(1.0), None, false), "as it came");
        app.world_mut().entity_mut(root).insert(grass_and_dirt());
        app.update();
        bake(&mut app, first);
        app.update();
        assert_eq!(shown(&app, first), (Some(0.25), Some(255), true), "layers, then light");

        // Light first, the layers chosen after.
        let root = app.world_mut().spawn(Look { glow: true, ..default() }).id();
        let second = part(&mut app, root);
        app.update();
        assert_eq!(shown(&app, second), (Some(1.0), None, false), "without layers nothing changes");
        bake(&mut app, second);
        app.world_mut().entity_mut(root).insert(grass_and_dirt());
        app.update();
        assert_eq!(shown(&app, second), (Some(0.25), Some(255), true), "light, then layers");

        // Nothing painted on it: it says so, until there's a mask.
        let bare = app.world_mut().resource_mut::<Assets<Mesh>>().add(Cuboid::from_length(1.0));
        let root = app.world_mut().spawn((grass_and_dirt(), Mesh3d(bare), MeshMaterial3d(material.clone()))).id();
        app.update();
        assert_eq!(shown(&app, root), (None, None, false));
        assert!(app.world().get::<TextureLayersProblem>(root).unwrap().0.contains("Blender"));
        app.world_mut().get_mut::<Look>(root).unwrap().layers.mask = Some("paths.png".into());
        app.update();
        assert!(app.world().get::<TextureLayersProblem>(root).is_none() && shown(&app, root).2);
    }
}
