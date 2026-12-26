//! Materials kept as files of `assets/` (`Wall.material.ron`), each shown by as many objects
//! as use it. Unreal: a Material asset, a mesh's material slots and a component's Override
//! Materials.
//!
//! - **A file** ([`MaterialAsset`]) says how a surface looks: its colour and texture, how
//!   that repeats and moves, whether it glows, is see-through or cut out, blocky or smooth
//!   up close, drawn from both sides, and what its vertex colours are. Read by the asset
//!   server, so the editor sees a change to it at once.
//! - **Slots**: each part of a model has the material Blender gave it, by that material's
//!   name; a shape has one, [`SHAPE_SLOT`]. An object's [`MaterialSlots`] says which file
//!   shows in which slot instead of its own; the others keep theirs. Its own settings
//!   (Properties > Material, [`crate::look::Look`]) are then changed on top of the file's,
//!   as they were on its own.
//! - Every object showing one file shares one material on the graphics card: changing the
//!   file changes them all.

use std::collections::BTreeMap;

use bevy::{
    asset::{io::Reader, AssetLoadFailedEvent, AssetLoader, LoadContext, LoadState},
    gltf::GltfMaterialName,
    image::{ImageFilterMode, ImageSampler, ImageSamplerDescriptor},
    platform::collections::{HashMap, HashSet},
    prelude::*,
};
use serde::{Deserialize, Serialize};

use crate::{
    bake::{BakeCountdown, LightBaked, StaticGeometry},
    level::{is_one, LevelObject, ObjectKind},
    look::{Look, OwnMaterial},
    physics::{object_of, parts_of},
    render::{leaves::SurfaceLeaves, NosMaterial},
};

/// The ending of a material's file: `Wall.material.ron`. Unreal: a Material asset.
pub const MATERIAL_EXTENSION: &str = "material.ron";

/// The name of a shape's one slot, and of a model's part whose material has no name.
/// Unreal: a basic shape's one material slot.
pub const SHAPE_SLOT: &str = "Material";

/// Whether `path` is a material's file, by its ending.
pub fn is_material_file(path: &str) -> bool {
    path.to_ascii_lowercase().ends_with(&format!(".{MATERIAL_EXTENSION}"))
}

/// A material's file: how a surface looks. Unreal: a Material asset's settings (Base Color,
/// Emissive, Blend Mode, Two Sided, a texture's Filter).
#[derive(Asset, TypePath, Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MaterialAsset {
    /// sRGB, times its texture. The last of the four is how solid it is, where it's
    /// see-through.
    pub colour: [f32; 4],
    /// A path in `assets/`; `None` for its colour alone.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub texture: Option<String>,
    /// How often the texture repeats, times the mesh's own coordinates.
    pub tiling: [f32; 2],
    /// The texture moves by itself, in textures per second: water, static, a conveyor.
    pub scroll: [f32; 2],
    /// Full brightness whatever the light: neon, screens. Unreal: an Unlit or Emissive
    /// material.
    pub glow: bool,
    /// Times the brightness of what glows, lit per pixel ([`NosMaterial::glow_brightness`]);
    /// not written at 1.
    #[serde(skip_serializing_if = "is_one")]
    pub glow_brightness: f32,
    /// Solid, see-through, cut out or added. Unreal: Blend Mode.
    pub blend: Blend,
    /// How its texture looks up close: as the texture's import settings say, or blocky or
    /// smooth for this material alone.
    pub filter: MaterialFilter,
    /// The backs of its faces are drawn too. Unreal: Two Sided.
    pub both_sides: bool,
    /// What a mesh's vertex colours are to it: the light baked into them (the PS2 way, and
    /// what baking writes), or colours it's tinted with.
    pub vertex_colours: VertexColours,
    /// Lit per pixel: 0 a mirror's sharp highlights, 1 none. Unreal: Roughness.
    pub roughness: f32,
    /// Lit per pixel: how much like metal it is, 0 to 1. Unreal: Metallic.
    pub metallic: f32,
}

/// How a material is laid over what's behind it. Unreal: Blend Mode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Blend {
    /// Unreal: Opaque.
    #[default]
    Solid,
    /// As solid as its colour's alpha times its texture's: glass, smoke. Needs no baked
    /// light. Unreal: Translucent.
    SeeThrough,
    /// Where its texture's alpha is under a half there's nothing: leaves, a fence. Unreal:
    /// Masked.
    CutOut,
    /// Its colour added to what's behind: light, sparks. Unreal: Additive.
    Added,
}

/// How a material's texture looks up close.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MaterialFilter {
    /// As its texture's import settings say.
    #[default]
    Texture,
    /// Its pixels are seen, as the PS2's.
    Blocky,
    /// Blurred between its pixels. A copy of the texture is kept for it.
    Smooth,
}

/// What a mesh's vertex colours are to a material.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum VertexColours {
    /// The light baked into them, in place of the level's: the PS2 way, what baking writes.
    #[default]
    Light,
    /// Colours it's tinted with, lit by the level's light.
    Tint,
}

impl Default for MaterialAsset {
    fn default() -> Self {
        Self {
            colour: [1.0; 4],
            texture: None,
            tiling: [1.0; 2],
            scroll: [0.0; 2],
            glow: false,
            glow_brightness: 1.0,
            blend: Blend::Solid,
            filter: MaterialFilter::Texture,
            both_sides: false,
            vertex_colours: VertexColours::Light,
            // Matte, as a shape's (`NosMaterial`'s default).
            roughness: 1.0,
            metallic: 0.0,
        }
    }
}

impl MaterialAsset {
    /// Reads a material's file's text.
    pub fn from_text(text: &str) -> Result<Self, String> {
        ron::from_str(text).map_err(|e| e.to_string())
    }

    /// As its file has it.
    pub fn to_text(&self) -> String {
        let pretty = ron::ser::PrettyConfig::new().struct_names(false).indentor("    ".to_owned()).new_line("\n".to_owned());
        ron::ser::to_string_pretty(self, pretty).unwrap_or_default() + "\n"
    }

    /// Reads a material's file.
    pub fn load(path: &std::path::Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        Self::from_text(&text).map_err(|e| format!("{}: {e}", path.display()))
    }

    /// Writes it to a material's file.
    pub fn save(&self, path: &std::path::Path) -> Result<(), String> {
        std::fs::write(path, self.to_text()).map_err(|e| format!("{}: {e}", path.display()))
    }

    /// The files it uses.
    pub fn files_mut(&mut self) -> impl Iterator<Item = &mut String> {
        self.texture.as_mut().into_iter()
    }

    /// The material the engine draws it with, showing `texture`.
    pub fn surface(&self, texture: Option<Handle<Image>>) -> NosMaterial {
        let [r, g, b, a] = self.colour;
        let (alpha, alpha_mode) = match self.blend {
            Blend::Solid => (1.0, AlphaMode::Opaque),
            Blend::SeeThrough => (a.clamp(0.0, 1.0), AlphaMode::Blend),
            Blend::CutOut => (1.0, AlphaMode::Mask(0.5)),
            Blend::Added => (1.0, AlphaMode::Add),
        };
        NosMaterial {
            texture,
            base_color: Color::srgba(r, g, b, alpha),
            unlit: self.glow,
            glow_brightness: self.glow_brightness,
            vertex_color_is_lighting: self.vertex_colours == VertexColours::Light,
            alpha_mode,
            tiling: self.tiling.into(),
            scroll: self.scroll.into(),
            roughness: self.roughness.clamp(0.0, 1.0),
            metallic: self.metallic.clamp(0.0, 1.0),
            leaves: SurfaceLeaves { both_sides: self.both_sides, ..default() },
            ..default()
        }
    }

    /// The material a shape (`kind`, a [`ObjectKind::Primitive`]) shows with its own
    /// settings and those of `look` that a material has; `None` for another kind. What
    /// "Make a material from this" writes: shown in its slot, with `look` left with only
    /// what a material doesn't have ([`MaterialAsset::left_of`]), it looks as it did.
    pub fn of_shape(kind: &ObjectKind, look: &Look) -> Option<Self> {
        let ObjectKind::Primitive { color, texture, vertex_color_is_lighting, glow, glow_brightness, .. } = kind else { return None };
        let colour: [f32; 4] = std::array::from_fn(|nth| color[nth] * look.tint[nth]);
        Some(Self {
            colour,
            texture: look.texture.clone().or_else(|| texture.clone()),
            tiling: look.tiling,
            scroll: look.scroll,
            glow: *glow || look.glow,
            glow_brightness: glow_brightness * look.glow_brightness,
            blend: if colour[3] < 1.0 { Blend::SeeThrough } else { Blend::Solid },
            vertex_colours: if *vertex_color_is_lighting { VertexColours::Light } else { VertexColours::Tint },
            ..default()
        })
    }

    /// A part's own material (Blender's, as the engine draws it) as a file has it, its
    /// texture at `texture` (its path in `assets/`): what "Make a material from this" writes
    /// for a slot of a model, shown there with the object's look on top as before. A file
    /// has no normal or roughness map: those are left out.
    pub fn of_surface(surface: &NosMaterial, texture: Option<String>) -> Self {
        let blend = match surface.alpha_mode {
            AlphaMode::Opaque => Blend::Solid,
            AlphaMode::Mask(_) => Blend::CutOut,
            AlphaMode::Add | AlphaMode::Multiply => Blend::Added,
            _ => Blend::SeeThrough,
        };
        Self {
            // (As a person would write it: what the engine works out of Blender's isn't.)
            colour: surface.base_color.to_srgba().to_f32_array().map(|v| (v * 10_000.0).round() / 10_000.0),
            texture,
            tiling: surface.tiling.into(),
            scroll: surface.scroll.into(),
            glow: surface.unlit,
            glow_brightness: surface.glow_brightness,
            blend,
            filter: MaterialFilter::Texture,
            both_sides: surface.leaves.both_sides,
            vertex_colours: if surface.vertex_color_is_lighting { VertexColours::Light } else { VertexColours::Tint },
            roughness: surface.roughness,
            metallic: surface.metallic,
        }
    }

    /// `look` without what [`MaterialAsset::of_shape`] took into a material: its
    /// texture layers, wind and leaves.
    pub fn left_of(look: &Look) -> Look {
        Look { layers: look.layers.clone(), sway: look.sway, leaves: look.leaves, ..default() }
    }
}

/// Reads `.material.ron` files.
#[derive(Default)]
struct MaterialLoader;

impl AssetLoader for MaterialLoader {
    type Asset = MaterialAsset;
    type Settings = ();
    type Error = std::io::Error;

    async fn load(&self, reader: &mut dyn Reader, _: &(), _: &mut LoadContext<'_>) -> Result<MaterialAsset, Self::Error> {
        let mut bytes = Vec::new();
        reader.read_to_end(&mut bytes).await?;
        MaterialAsset::from_text(&String::from_utf8_lossy(&bytes)).map_err(std::io::Error::other)
    }

    fn extensions(&self) -> &[&str] {
        &[MATERIAL_EXTENSION]
    }
}

/// On an object: the material files its slots show in place of their own, by slot (the
/// name of a part's material from Blender, or [`SHAPE_SLOT`]). Unreal: a mesh component's
/// Override Materials.
#[derive(Component, Clone, Debug, Default, PartialEq)]
pub struct MaterialSlots(pub BTreeMap<String, String>);

/// On an object: a material file asked for in every slot before its model was there
/// ([`crate::actor::RenderingGroup::set_material`] with no slot), put in each as it comes.
#[derive(Component, Clone, Debug, PartialEq)]
pub(crate) struct EverySlot(pub(crate) String);

/// On a part showing a material file: the material it has of its own, and the one it shows.
#[derive(Component, Clone, Debug)]
pub(crate) struct SlotFilled {
    own: Handle<NosMaterial>,
    shown: Handle<NosMaterial>,
}

/// The material files objects use, each read once and drawn with one material.
#[derive(Resource, Default)]
pub struct MaterialFiles {
    /// By the path they were asked for by.
    held: HashMap<String, Handle<MaterialAsset>>,
    /// What each is drawn with once read, and the texture it's made again as that's read,
    /// fails or changes, if any ([`texture_of`]).
    made: HashMap<AssetId<MaterialAsset>, (Handle<NosMaterial>, Option<Handle<Image>>)>,
    /// Copies of textures filtered otherwise than their own ([`MaterialFilter`]).
    filtered: HashMap<(AssetId<Image>, MaterialFilter), Handle<Image>>,
}

impl MaterialFiles {
    /// Whether a material file asked for is still being read: baking waits for it.
    pub fn is_loading(&self, server: &AssetServer) -> bool {
        self.held.values().any(|file| matches!(server.get_load_state(file), Some(LoadState::Loading)))
    }

    fn handle(&mut self, path: &str, server: &AssetServer) -> Handle<MaterialAsset> {
        self.held.entry(path.to_owned()).or_insert_with(|| server.load(path.to_owned())).clone()
    }

    /// The material a tool draws `file` with apart from the level's (a preview): its
    /// texture filtered as it says, once the texture is there; its colour alone while the
    /// texture can't be read. With the texture to make it again as that's read, fails or
    /// changes (kept, so the texture is read again when its file comes), if any.
    pub fn surface_of(&mut self, file: &MaterialAsset, server: &AssetServer, images: &mut Assets<Image>) -> (NosMaterial, Option<Handle<Image>>) {
        let (texture, follows) = texture_of(file, server, images, &mut self.filtered);
        (file.surface(texture), follows)
    }

    /// The material `file` is drawn with, once it's read.
    fn made(&self, file: AssetId<MaterialAsset>) -> Option<&Handle<NosMaterial>> {
        self.made.get(&file).map(|(made, _)| made)
    }
}

/// A material's texture as it's to be shown: itself, or a copy filtered as it says once the
/// texture is there (itself meanwhile); none while it can't be read (not in `assets/`, or
/// broken), so the material shows its colour alone rather than nothing. With the texture
/// the material is to be made again as that's read, fails or changes: one still being read
/// or that can't be, and the one a filtered copy is of.
fn texture_of(material: &MaterialAsset, server: &AssetServer, images: &mut Assets<Image>, filtered: &mut HashMap<(AssetId<Image>, MaterialFilter), Handle<Image>>) -> (Option<Handle<Image>>, Option<Handle<Image>>) {
    let Some(path) = &material.texture else { return (None, None) };
    // The one held, if any: asked for again, one that failed is read again (and fails
    // again) each time. It's read again when its file comes.
    let texture: Handle<Image> = server.get_handle(path.as_str()).unwrap_or_else(|| server.load(path.clone()));
    // (The level's checks say which.)
    if !images.contains(&texture) && matches!(server.get_load_state(&texture), Some(LoadState::Failed(_))) {
        return (None, Some(texture));
    }
    if material.filter == MaterialFilter::Texture {
        let follows = (!images.contains(&texture)).then(|| texture.clone());
        return (Some(texture), follows);
    }
    if let Some(copy) = filtered.get(&(texture.id(), material.filter)) {
        return (Some(copy.clone()), Some(texture));
    }
    match images.get(&texture).filter(|image| !crate::render::mipmap::is_waiting(texture.id(), image, server)) {
        Some(image) => {
            let copy = images.add(filtered_copy(image, material.filter));
            filtered.insert((texture.id(), material.filter), copy.clone());
            (Some(copy), Some(texture))
        }
        None => (Some(texture.clone()), Some(texture)),
    }
}

/// Whether `material` shows the texture `follows`, which can't be read: it's to be made
/// again with its colour alone (the asset server says a failure only to those that ask).
pub(crate) fn shows_unreadable(material: Option<&NosMaterial>, follows: &Handle<Image>, images: &Assets<Image>, server: &AssetServer) -> bool {
    material.is_some_and(|material| material.texture.as_ref().is_some_and(|texture| texture.id() == follows.id()))
        && !images.contains(follows)
        && matches!(server.get_load_state(follows), Some(LoadState::Failed(_)))
}

/// The images read, changed or failed since it last looked: those materials follow.
pub(crate) fn images_changed(events: &mut EventReader<AssetEvent<Image>>, failures: &mut EventReader<AssetLoadFailedEvent<Image>>) -> HashSet<AssetId<Image>> {
    let mut changed: HashSet<AssetId<Image>> = events
        .read()
        .filter_map(|event| match event {
            AssetEvent::Added { id } | AssetEvent::Modified { id } | AssetEvent::LoadedWithDependencies { id } => Some(*id),
            _ => None,
        })
        .collect();
    changed.extend(failures.read().map(|failure| failure.id));
    changed
}

/// `image` blocky or smooth up close; far away as it was.
fn filtered_copy(image: &Image, filter: MaterialFilter) -> Image {
    let mut copy = image.clone();
    let mut sampler = match &image.sampler {
        ImageSampler::Descriptor(sampler) => sampler.clone(),
        ImageSampler::Default => ImageSamplerDescriptor {
            address_mode_u: bevy::image::ImageAddressMode::Repeat,
            address_mode_v: bevy::image::ImageAddressMode::Repeat,
            ..ImageSamplerDescriptor::nearest()
        },
    };
    sampler.mag_filter = if filter == MaterialFilter::Smooth { ImageFilterMode::Linear } else { ImageFilterMode::Nearest };
    if image.texture_descriptor.mip_level_count <= 1 {
        sampler.min_filter = sampler.mag_filter;
    }
    copy.sampler = ImageSampler::Descriptor(sampler);
    copy
}

/// What a part's slot is called: its material's name from Blender, else [`SHAPE_SLOT`].
pub fn slot_name(name: Option<&GltfMaterialName>) -> &str {
    name.map(|name| name.0.as_str()).filter(|name| !name.is_empty()).unwrap_or(SHAPE_SLOT)
}

/// The slots of an object's parts that have a mesh, each once, in the order of its parts:
/// none until its model is there. Unreal: `UPrimitiveComponent::GetMaterialSlotNames`.
pub fn slots_of(world: &World, object: Entity) -> Vec<String> {
    let mut slots: Vec<String> = Vec::new();
    for part in crate::physics::own_parts(world, object) {
        if world.get::<MeshMaterial3d<NosMaterial>>(part).is_none() {
            continue;
        }
        let slot = slot_name(world.get::<GltfMaterialName>(part)).to_owned();
        if !slots.contains(&slot) {
            slots.push(slot);
        }
    }
    slots
}

/// Each slot of an object's parts, each once in the order of its parts ([`slots_of`]), with
/// the material it has of its own as a file would have it ([`MaterialAsset::of_surface`]),
/// whatever file it shows now. None until its model is there.
pub fn own_slots(world: &World, object: Entity) -> Vec<(String, MaterialAsset)> {
    let Some(materials) = world.get_resource::<Assets<NosMaterial>>() else { return Vec::new() };
    let server = world.get_resource::<AssetServer>();
    let mut slots: Vec<(String, MaterialAsset)> = Vec::new();
    for part in crate::physics::own_parts(world, object) {
        let Some(shown) = world.get::<MeshMaterial3d<NosMaterial>>(part) else { continue };
        let slot = slot_name(world.get::<GltfMaterialName>(part));
        if slots.iter().any(|(name, _)| name == slot) {
            continue;
        }
        let base = world.get::<OwnMaterial>(part).map_or(&shown.0, |own| &own.0);
        let own = world.get::<SlotFilled>(part).filter(|filled| filled.shown == *base).map_or(base, |filled| &filled.own);
        let Some(own) = materials.get(own) else { continue };
        let texture = own.texture.as_ref().and_then(|texture| server?.get_path(texture)).map(|path| path.to_string().replace('\\', "/"));
        slots.push((slot.to_owned(), MaterialAsset::of_surface(own, texture)));
    }
    slots
}

/// Material files read by the asset server, and what draws them: part of the look plugin
/// ([`crate::look::LookPlugin`]), so its systems are where its own are.
pub(crate) fn build(app: &mut App) {
    app.init_asset::<MaterialAsset>().register_asset_loader(MaterialLoader).init_resource::<MaterialFiles>();
}

/// A part of an object, as slots see it.
type SlotPart<'a> = (
    &'a MeshMaterial3d<NosMaterial>,
    Option<&'a OwnMaterial>,
    Option<&'a SlotFilled>,
    Option<&'a GltfMaterialName>,
    Has<LightBaked>,
);

/// Shows in each slot of each object the material file its [`MaterialSlots`] says, or its
/// own again: as an object's slots change, as its parts come, as their own materials are
/// made anew (a shape's settings edited), and as a file is read or changed. A file being
/// read leaves the slot as it was until it's there; one that can't be read, its own. A
/// part with a look ([`Look`]) has it made again from the file's material.
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
pub(crate) fn fill_slots(
    mut commands: Commands,
    (changed, mut removed, all_slots): (Query<Entity, Changed<MaterialSlots>>, RemovedComponents<MaterialSlots>, Query<(Entity, &MaterialSlots)>),
    new_parts: Query<Entity, Or<(Added<MeshMaterial3d<NosMaterial>>, Changed<MeshMaterial3d<NosMaterial>>)>>,
    (children, parents, objects): (Query<&Children>, Query<&ChildOf>, Query<(), With<LevelObject>>),
    (parts, statics): (Query<SlotPart>, Query<(), With<StaticGeometry>>),
    mut looks: Query<&mut Look>,
    (mut events, mut image_events, mut image_failures): (EventReader<AssetEvent<MaterialAsset>>, EventReader<AssetEvent<Image>>, EventReader<AssetLoadFailedEvent<Image>>),
    files_read: Res<Assets<MaterialAsset>>,
    (mut materials, mut images): (ResMut<Assets<NosMaterial>>, ResMut<Assets<Image>>),
    server: Res<AssetServer>,
    mut files: ResMut<MaterialFiles>,
    mut bake: ResMut<BakeCountdown>,
) {
    let files = &mut *files;
    // Files read or changed: their materials made, or made again in their place, so all
    // that show one follow.
    let mut read: HashSet<AssetId<MaterialAsset>> = HashSet::default();
    for event in events.read() {
        match event {
            AssetEvent::Added { id } | AssetEvent::Modified { id } | AssetEvent::LoadedWithDependencies { id } => drop(read.insert(*id)),
            AssetEvent::Removed { id } | AssetEvent::Unused { id } => drop(files.made.remove(id)),
        }
    }
    // Their textures read, failed or changed (only their own: a video's frames, or a
    // filtered copy just made, are no one's here).
    let textures = images_changed(&mut image_events, &mut image_failures);
    if !textures.is_empty() {
        files.filtered.retain(|(of, _), _| !textures.contains(of));
    }
    let following = files.made.iter().filter(|(_, (made, follows))| {
        follows.as_ref().is_some_and(|t| textures.contains(&t.id()) || shows_unreadable(materials.get(made), t, &images, &server))
    });
    read.extend(following.map(|(id, _)| *id).collect::<Vec<_>>());
    let fresh = read;
    for id in &fresh {
        let id = *id;
        let Some(file) = files_read.get(id) else { continue };
        let (texture, follows) = texture_of(file, &server, &mut images, &mut files.filtered);
        let mut surface = file.surface(texture);
        match files.made.get_mut(&id) {
            Some((made, waits_for)) => {
                // What the engine keeps in it stays.
                if let Some(old) = materials.get(&*made) {
                    (surface.lightmaps, surface.wind) = (old.lightmaps.clone(), old.wind.clone());
                }
                if materials.get(&*made).is_none_or(|old| !same_surface(old, &surface)) {
                    materials.insert(made.id(), surface);
                }
                *waits_for = follows;
            }
            None => drop(files.made.insert(id, (materials.add(surface), follows))),
        }
    }

    let of = |part: Entity| object_of(part, |e| parents.get(e).ok().map(ChildOf::parent), |e| objects.contains(e));
    let mut roots: HashSet<Entity> = changed.iter().chain(removed.read()).collect();
    roots.extend(new_parts.iter().map(of).filter(|root| all_slots.contains(*root)));
    // Those that show a file read just now: until then they showed what they had.
    let fresh: HashSet<AssetId<NosMaterial>> = fresh.iter().filter_map(|id| files.made(*id)).map(Handle::id).collect();
    if !fresh.is_empty() {
        for (root, slots) in &all_slots {
            let made = |path: &String| files.held.get(path).and_then(|file| files.made(file.id()));
            if slots.0.values().any(|path| made(path).is_some_and(|made| fresh.contains(&made.id()))) {
                roots.insert(root);
            }
        }
    }

    for root in roots {
        let slots = all_slots.get(root).ok().map(|(_, slots)| slots);
        let own = parts_of(root, |e| children.get(e).map(|c| c.to_vec()).unwrap_or_default(), |e| objects.contains(e));
        let mut looked_again = false;
        for part in own {
            let Ok((shown, own_material, filled, name, baked)) = parts.get(part) else { continue };
            let base = own_material.map_or(&shown.0, |own| &own.0);
            // What it has of its own: what it had, unless something else gave it another.
            let own_now = match filled {
                Some(filled) if filled.shown == *base => filled.own.clone(),
                _ => base.clone(),
            };
            // (One that isn't a material's file is said by the level's checks.)
            let path = slots.and_then(|slots| slots.0.get(slot_name(name))).filter(|path| is_material_file(path));
            let wanted = path.map(|path| files.handle(path, &server)).map(|file| match files.made(file.id()) {
                Some(made) => made.clone(),
                // Not read yet: as it is until then. Can't be read: its own.
                None if matches!(server.get_load_state(&file), Some(LoadState::Failed(_))) => own_now.clone(),
                None => base.clone(),
            });
            let wanted = wanted.unwrap_or_else(|| own_now.clone());
            if wanted != *base {
                match own_material {
                    Some(_) => {
                        commands.entity(part).insert(OwnMaterial(wanted.clone()));
                        looked_again = true;
                    }
                    None => drop(commands.entity(part).insert(MeshMaterial3d(wanted.clone()))),
                }
                if baked && statics.contains(root) {
                    bake.0 = Some(20);
                }
            } else if fresh.contains(&wanted.id()) && own_material.is_some() {
                looked_again = true;
            }
            match wanted != own_now {
                true => drop(commands.entity(part).insert(SlotFilled { own: own_now, shown: wanted })),
                false if filled.is_some() => drop(commands.entity(part).remove::<SlotFilled>()),
                false => {}
            }
        }
        if looked_again {
            if let Ok(mut look) = looks.get_mut(root) {
                look.set_changed();
            }
        }
    }
}

/// Puts the material file asked for in every slot of an object before its model was there
/// ([`EverySlot`]) in each slot, once it has some.
pub(crate) fn fill_every_slot(
    mut commands: Commands,
    waiting: Query<(Entity, &EverySlot, Option<&MaterialSlots>)>,
    (children, objects): (Query<&Children>, Query<(), With<LevelObject>>),
    parts: Query<Option<&GltfMaterialName>, With<MeshMaterial3d<NosMaterial>>>,
) {
    for (object, every, slots) in &waiting {
        let own = parts_of(object, |e| children.get(e).map(|c| c.to_vec()).unwrap_or_default(), |e| objects.contains(e));
        let names: Vec<&str> = own.into_iter().filter_map(|part| parts.get(part).ok()).map(slot_name).collect();
        if names.is_empty() {
            continue;
        }
        // Those set since it was asked for keep theirs.
        let mut now = slots.map(|slots| slots.0.clone()).unwrap_or_default();
        for name in names {
            now.entry(name.to_owned()).or_insert_with(|| every.0.clone());
        }
        commands.entity(object).insert(MaterialSlots(now)).remove::<EverySlot>();
    }
}

/// Whether two materials made of files draw the same.
fn same_surface(a: &NosMaterial, b: &NosMaterial) -> bool {
    (a.texture.as_ref().map(Handle::id), a.base_color, a.unlit, a.glow_brightness, a.vertex_color_is_lighting, a.alpha_mode, a.tiling, a.scroll, a.roughness, a.metallic, a.leaves)
        == (b.texture.as_ref().map(Handle::id), b.base_color, b.unlit, b.glow_brightness, b.vertex_color_is_lighting, b.alpha_mode, b.tiling, b.scroll, b.roughness, b.metallic, b.leaves)
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::*;
    use crate::{
        level::{apply_object, object_data, primitive_material, spawn_object, LevelObjectData, Shape},
        look::LookPlugin,
        testing::{solid, test_app_of},
    };

    /// An empty folder of its own for a test's files.
    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nos_materials_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn app_in(folder: &Path) -> App {
        let assets = AssetPlugin { file_path: folder.to_string_lossy().into_owned(), watch_for_changes_override: Some(false), ..default() };
        let mut app = test_app_of(App::new(), assets, 60.0, LookPlugin);
        app.init_resource::<BakeCountdown>();
        app.register_asset_loader(bevy::image::ImageLoader::new(bevy::image::CompressedImageFormats::NONE));
        app
    }

    /// A picture of one colour, as a file of the folder.
    fn picture(folder: &Path, name: &str, red: u8) {
        use bevy::{asset::RenderAssetUsages, render::render_resource::{Extent3d, TextureDimension, TextureFormat}};
        let size = Extent3d { width: 4, height: 4, depth_or_array_layers: 1 };
        let picture = Image::new_fill(size, TextureDimension::D2, &[red, 0, 0, 255], TextureFormat::Rgba8UnormSrgb, RenderAssetUsages::default());
        picture.try_into_dynamic().unwrap().into_rgb8().save(folder.join(name)).unwrap();
    }

    /// The texture of what `part` is drawn with.
    fn texture(app: &App, part: Entity) -> Option<AssetId<Image>> {
        let handle = &app.world().get::<MeshMaterial3d<NosMaterial>>(part).unwrap().0;
        app.world().resource::<Assets<NosMaterial>>().get(handle).unwrap().texture.as_ref().map(Handle::id)
    }

    /// An object whose model has parts with these materials from Blender (`None`: one with
    /// no name), each its own colour: the object, and its parts in that order.
    fn model_with(app: &mut App, names: &[Option<&str>]) -> (Entity, Vec<Entity>) {
        let object = spawn_object(app.world_mut(), &LevelObjectData::new("Shelf", Transform::IDENTITY, ObjectKind::Empty));
        let parts = names
            .iter()
            .enumerate()
            .map(|(i, name)| {
                let grey = i as f32 / 10.0;
                let own = app.world_mut().resource_mut::<Assets<NosMaterial>>().add(NosMaterial { base_color: Color::srgb(grey, grey, grey), ..default() });
                let mut part = app.world_mut().spawn((MeshMaterial3d(own), ChildOf(object)));
                if let Some(name) = name {
                    part.insert(GltfMaterialName((*name).to_owned()));
                }
                part.id()
            })
            .collect();
        (object, parts)
    }

    /// Frames until `done`, files read meanwhile.
    fn until(app: &mut App, done: impl Fn(&App) -> bool) -> bool {
        for _ in 0..400 {
            app.update();
            if done(app) {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        false
    }

    /// The material `part` is drawn with, and its colour.
    fn shown(app: &App, part: Entity) -> (AssetId<NosMaterial>, Srgba) {
        let handle = &app.world().get::<MeshMaterial3d<NosMaterial>>(part).unwrap().0;
        (handle.id(), app.world().resource::<Assets<NosMaterial>>().get(handle).unwrap().base_color.to_srgba())
    }

    fn near(a: Srgba, b: [f32; 3]) -> bool {
        (a.red - b[0]).abs() < 0.01 && (a.green - b[1]).abs() < 0.01 && (a.blue - b[2]).abs() < 0.01
    }

    #[test]
    fn a_material_file_reads_as_it_was_written() {
        let material = MaterialAsset {
            colour: [0.5, 0.25, 1.0, 0.5],
            texture: Some("Textures/brick.png".into()),
            tiling: [2.0, 3.0],
            blend: Blend::SeeThrough,
            filter: MaterialFilter::Blocky,
            ..default()
        };
        assert_eq!(MaterialAsset::from_text(&material.to_text()).unwrap(), material);
        assert!(!material.to_text().contains("glow_brightness"), "not written at 1");
        assert!(!material.to_text().contains('\r'), "the same file written on any system");
        assert!(!MaterialAsset::default().to_text().contains("texture"), "none");
        // What isn't written is as a new one's.
        assert_eq!(MaterialAsset::from_text("(texture: Some(\"a.png\"))").unwrap(), MaterialAsset { texture: Some("a.png".into()), ..default() });
        assert!(MaterialAsset::from_text("(colour: 3)").is_err());
        assert!(is_material_file("Materials/Wall.MATERIAL.ron") && !is_material_file("Wall.ron") && !is_material_file("wall.png"));
        let mut named = material.clone();
        named.files_mut().for_each(|file| *file = file.replace("Textures", "Moved"));
        assert_eq!(named.texture.as_deref(), Some("Moved/brick.png"));
    }

    #[test]
    fn a_material_is_drawn_as_its_file_says() {
        let blends = [(Blend::Solid, AlphaMode::Opaque), (Blend::SeeThrough, AlphaMode::Blend), (Blend::CutOut, AlphaMode::Mask(0.5)), (Blend::Added, AlphaMode::Add)];
        for (blend, mode) in blends {
            assert_eq!(MaterialAsset { blend, ..default() }.surface(None).alpha_mode, mode);
        }
        assert_eq!(MaterialAsset { colour: [1.0, 1.0, 1.0, 0.3], ..default() }.surface(None).base_color.alpha(), 1.0, "solid whatever its alpha");
        let glass = MaterialAsset { colour: [1.0, 1.0, 1.0, 0.3], blend: Blend::SeeThrough, ..default() }.surface(None);
        assert!((glass.base_color.alpha() - 0.3).abs() < 1e-6);
        let tinted = MaterialAsset { vertex_colours: VertexColours::Tint, glow: true, both_sides: true, tiling: [2.0, 4.0], scroll: [0.5, 0.0], ..default() }.surface(None);
        assert!(!tinted.vertex_color_is_lighting && tinted.unlit && tinted.leaves.both_sides);
        assert_eq!((tinted.tiling, tinted.scroll), (Vec2::new(2.0, 4.0), Vec2::new(0.5, 0.0)));
    }

    /// Make a Material from This: a shape's settings and its look's, in a file that shows
    /// it as it was.
    #[test]
    fn a_material_made_from_a_shape_shows_it_as_it_was() {
        let mut kind = solid(Shape::Cuboid { size: [1.0; 3] }, Transform::IDENTITY).kind;
        if let ObjectKind::Primitive { color, glow, texture, .. } = &mut kind {
            (*color, *glow, *texture) = ([0.5, 0.6, 0.7, 1.0], true, Some("Textures/a.png".into()));
        }
        let mut images = Assets::<Image>::default();
        let own = primitive_material(&kind, None, &mut images).unwrap();
        let file = MaterialAsset::of_shape(&kind, &Look::default()).unwrap();
        assert!(same_surface(&own, &file.surface(None)), "as the shape was");
        assert_eq!((file.texture.as_deref(), file.blend), (Some("Textures/a.png"), Blend::Solid));
        let look = Look { tint: [0.5, 1.0, 1.0, 0.5], tiling: [2.0, 2.0], texture: Some("Textures/b.png".into()), ..default() };
        let file = MaterialAsset::of_shape(&kind, &look).unwrap();
        assert_eq!((file.colour, file.tiling, file.blend), ([0.25, 0.6, 0.7, 0.5], [2.0, 2.0], Blend::SeeThrough));
        assert_eq!(file.texture.as_deref(), Some("Textures/b.png"), "the look's texture, shown in place of its own");
        assert_eq!(MaterialAsset::left_of(&look), Look::default(), "all of that is in the file now");
        assert!(MaterialAsset::of_shape(&ObjectKind::Mannequin, &look).is_none());
        // A model's part's own, the same way.
        let file = MaterialAsset { colour: [0.2, 0.4, 0.6, 0.5], tiling: [2.0, 1.0], blend: Blend::CutOut, both_sides: true, roughness: 0.5, ..default() };
        assert_eq!(MaterialAsset::of_surface(&file.surface(None), Some("a.png".into())), MaterialAsset { colour: [0.2, 0.4, 0.6, 1.0], texture: Some("a.png".into()), ..file });
    }

    /// Objects naming one file show one material, which follows the file as it's edited;
    /// a look is on top of it; with no file named, or one that isn't there, their own.
    #[test]
    fn slots_show_their_file_and_follow_it() {
        let dir = folder("slots");
        std::fs::write(dir.join("Red.material.ron"), MaterialAsset { colour: [1.0, 0.0, 0.0, 1.0], ..default() }.to_text()).unwrap();
        let mut app = app_in(&dir);
        let plain = solid(Shape::Cuboid { size: [1.0; 3] }, Transform::IDENTITY);
        let mut red = plain.clone();
        red.materials.insert(SHAPE_SLOT.into(), "Red.material.ron".into());
        let a = spawn_object(app.world_mut(), &red);
        let b = spawn_object(app.world_mut(), &LevelObjectData { transform: (&Transform::from_xyz(2.0, 0.0, 0.0)).into(), ..red.clone() });
        let c = spawn_object(app.world_mut(), &plain);
        assert!(until(&mut app, |app| near(shown(app, a).1, [1.0, 0.0, 0.0])), "the file's colour");
        assert_eq!(shown(&app, a).0, shown(&app, b).0, "one material for all that show the file");
        assert!(near(shown(&app, c).1, [1.0, 1.0, 1.0]), "its own");
        assert_eq!(object_data(app.world().entity(a)).unwrap(), red);
        assert_eq!(slots_of(app.world(), a), [SHAPE_SLOT]);
        let written = ron::to_string(&red).unwrap();
        assert!(written.contains("Red.material.ron") && !ron::to_string(&plain).unwrap().contains("materials"));
        assert_eq!(ron::from_str::<LevelObjectData>(&written).unwrap(), red);

        // Edited, as the Material tab does: all that show it follow, in the same material.
        let file = app.world().resource::<MaterialFiles>().held["Red.material.ron"].clone();
        let made = shown(&app, a).0;
        app.world_mut().resource_mut::<Assets<MaterialAsset>>().insert(file.id(), MaterialAsset { colour: [0.0, 0.0, 1.0, 1.0], ..default() });
        assert!(until(&mut app, |app| near(shown(app, b).1, [0.0, 0.0, 1.0])));
        assert_eq!((shown(&app, a).0, shown(&app, b).0), (made, made));

        // A look on top of the file's, and off again.
        let mut looked = red.clone();
        looked.look.tint = [1.0, 1.0, 0.5, 1.0];
        assert!(apply_object(app.world_mut(), a, &looked));
        assert!(until(&mut app, |app| near(shown(app, a).1, [0.0, 0.0, 0.5])), "{:?}", shown(&app, a));
        assert!(near(shown(&app, b).1, [0.0, 0.0, 1.0]), "the file's own material isn't changed by it");
        assert!(apply_object(app.world_mut(), a, &red));
        assert!(until(&mut app, |app| shown(app, a).0 == made));

        // Its own again, whatever it showed.
        assert!(apply_object(app.world_mut(), a, &plain));
        assert!(until(&mut app, |app| near(shown(app, a).1, [1.0, 1.0, 1.0])));
        assert!(app.world().get::<SlotFilled>(a).is_none());
        let mut gone = plain.clone();
        gone.materials.insert(SHAPE_SLOT.into(), "Gone.material.ron".into());
        assert!(apply_object(app.world_mut(), c, &gone));
        let failed = |app: &App| {
            let held = &app.world().resource::<MaterialFiles>().held;
            held.get("Gone.material.ron").is_some_and(|file| matches!(app.world().resource::<AssetServer>().get_load_state(file), Some(LoadState::Failed(_))))
        };
        assert!(until(&mut app, failed));
        app.update();
        assert!(near(shown(&app, c).1, [1.0, 1.0, 1.0]), "one that can't be read: its own");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A model's slots are its parts' materials from Blender, each once: a file in one shows
    /// on every part of that name and no other.
    #[test]
    fn a_models_slots_are_its_materials_from_blender() {
        let dir = folder("model_slots");
        std::fs::write(dir.join("Glass.material.ron"), MaterialAsset { colour: [0.0, 0.0, 1.0, 1.0], ..default() }.to_text()).unwrap();
        std::fs::write(dir.join("Oak.material.ron"), MaterialAsset { colour: [0.0, 1.0, 0.0, 1.0], ..default() }.to_text()).unwrap();
        let mut app = app_in(&dir);
        let (shelf, parts) = model_with(&mut app, &[Some("Wood"), Some("Glass"), Some("Wood"), None]);
        app.update();
        assert_eq!(slots_of(app.world(), shelf), ["Wood", "Glass", SHAPE_SLOT], "each once, in the order of its parts");
        let own: Vec<_> = parts.iter().map(|part| shown(&app, *part).0).collect();
        let owns = |app: &App| own_slots(app.world(), shelf).into_iter().map(|(slot, file)| (slot, file.colour[0])).collect::<Vec<_>>();
        assert_eq!(owns(&app), [("Wood".to_owned(), 0.0), ("Glass".to_owned(), 0.1), (SHAPE_SLOT.to_owned(), 0.3)]);

        let glass = BTreeMap::from([("Glass".to_owned(), "Glass.material.ron".to_owned())]);
        app.world_mut().entity_mut(shelf).insert(MaterialSlots(glass.clone()));
        assert!(until(&mut app, |app| near(shown(app, parts[1]).1, [0.0, 0.0, 1.0])));
        let now: Vec<_> = parts.iter().map(|part| shown(&app, *part).0).collect();
        assert_eq!((now[0], now[2], now[3]), (own[0], own[2], own[3]), "only the glass");
        assert_eq!(owns(&app)[1], ("Glass".to_owned(), 0.1), "what it has of its own, whatever it shows");

        let mut both = glass;
        both.insert("Wood".into(), "Oak.material.ron".into());
        app.world_mut().entity_mut(shelf).insert(MaterialSlots(both));
        assert!(until(&mut app, |app| near(shown(app, parts[0]).1, [0.0, 1.0, 0.0])));
        app.update();
        assert_eq!(shown(&app, parts[0]).0, shown(&app, parts[2]).0, "both wood parts show one material");
        assert!(near(shown(&app, parts[2]).1, [0.0, 1.0, 0.0]));
        assert_eq!(shown(&app, parts[3]).0, own[3], "the one with no name keeps its own");

        // Asked for in every slot before the model came: put in each as it comes, but for
        // a slot set meanwhile.
        let (later, _) = model_with(&mut app, &[]);
        app.world_mut().entity_mut(later).insert((EverySlot("Oak.material.ron".into()), MaterialSlots(BTreeMap::from([("Glass".to_owned(), "Glass.material.ron".to_owned())]))));
        app.update();
        assert!(app.world().get::<EverySlot>(later).is_some(), "no parts yet: still waiting");
        let names = [Some("Wood"), Some("Glass"), None];
        let parts: Vec<Entity> = names
            .iter()
            .map(|name| {
                let own = app.world_mut().resource_mut::<Assets<NosMaterial>>().add(NosMaterial::default());
                let mut part = app.world_mut().spawn((MeshMaterial3d(own), ChildOf(later)));
                name.map(|name| part.insert(GltfMaterialName(name.to_owned())));
                part.id()
            })
            .collect();
        assert!(until(&mut app, |app| app.world().get::<EverySlot>(later).is_none()));
        let slots = &app.world().get::<MaterialSlots>(later).unwrap().0;
        let wanted = [("Glass", "Glass.material.ron"), (SHAPE_SLOT, "Oak.material.ron"), ("Wood", "Oak.material.ron")];
        assert_eq!(slots.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect::<Vec<_>>(), wanted);
        assert!(until(&mut app, |app| near(shown(app, parts[0]).1, [0.0, 1.0, 0.0]) && near(shown(app, parts[1]).1, [0.0, 0.0, 1.0])));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A blocky material is made again as its own texture changes, never as another image
    /// does (a video's, every frame).
    #[test]
    fn a_material_follows_only_its_own_texture() {
        let dir = folder("own_texture");
        picture(&dir, "brick.png", 200);
        let blocky = MaterialAsset { texture: Some("brick.png".into()), filter: MaterialFilter::Blocky, ..default() };
        std::fs::write(dir.join("Blocky.material.ron"), blocky.to_text()).unwrap();
        let mut app = app_in(&dir);
        let mut data = solid(Shape::Cuboid { size: [1.0; 3] }, Transform::IDENTITY);
        data.materials.insert(SHAPE_SLOT.into(), "Blocky.material.ron".into());
        data.look.tint = [1.0, 0.5, 0.5, 1.0];
        let wall = spawn_object(app.world_mut(), &data);
        let brick: Handle<Image> = app.world().resource::<AssetServer>().load("brick.png");
        assert!(until(&mut app, |app| app.world().resource::<Assets<Image>>().contains(&brick) && texture(app, wall).is_some()));
        for _ in 0..20 {
            app.update();
        }
        let made = app.world().resource::<MaterialFiles>().made.values().next().unwrap().0.id();
        let video = app.world_mut().resource_mut::<Assets<Image>>().add(Image::default());
        let looked = app.world().entity(wall).get_ref::<Look>().unwrap().last_changed();
        let mut cursor = app.world().resource::<Events<AssetEvent<NosMaterial>>>().get_cursor();
        let mut remade = 0;
        for _ in 0..30 {
            app.world_mut().resource_mut::<Assets<Image>>().get_mut(&video).unwrap().data = Some(vec![0; 4]);
            app.update();
            let events = app.world().resource::<Events<AssetEvent<NosMaterial>>>();
            remade += cursor.read(events).filter(|event| matches!(event, AssetEvent::Modified { id } if *id == made)).count();
        }
        assert_eq!(remade, 0, "not made again for another image");
        assert_eq!(app.world().entity(wall).get_ref::<Look>().unwrap().last_changed(), looked, "nor its users' looks");

        // Its own texture changed: made again, its users' looks with it.
        app.world_mut().resource_mut::<Assets<Image>>().get_mut(&brick).unwrap().data = Some(vec![9; 64]);
        app.update();
        app.update();
        assert_ne!(app.world().entity(wall).get_ref::<Look>().unwrap().last_changed(), looked, "made again");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A material whose texture isn't there shows its colour alone (not nothing), and its
    /// texture once the file comes.
    #[test]
    fn a_missing_texture_leaves_the_colour_until_it_comes() {
        let dir = folder("missing_texture");
        let green = MaterialAsset { colour: [0.0, 1.0, 0.0, 1.0], texture: Some("late.png".into()), ..default() };
        std::fs::write(dir.join("Late.material.ron"), green.to_text()).unwrap();
        let mut app = app_in(&dir);
        let mut data = solid(Shape::Cuboid { size: [1.0; 3] }, Transform::IDENTITY);
        data.materials.insert(SHAPE_SLOT.into(), "Late.material.ron".into());
        let wall = spawn_object(app.world_mut(), &data);
        let failed = |app: &App| {
            let server = app.world().resource::<AssetServer>();
            server.get_handle::<Image>("late.png").is_some_and(|late| matches!(server.get_load_state(&late), Some(LoadState::Failed(_))))
        };
        assert!(until(&mut app, |app| failed(app) && near(shown(app, wall).1, [0.0, 1.0, 0.0]) && texture(app, wall).is_none()), "its colour alone");
        // And left so: not read again and again.
        let made = shown(&app, wall).0;
        let mut cursor = app.world().resource::<Events<AssetEvent<NosMaterial>>>().get_cursor();
        for _ in 0..20 {
            app.update();
            std::thread::sleep(std::time::Duration::from_millis(5));
            assert!(failed(&app), "not read again");
        }
        let events = app.world().resource::<Events<AssetEvent<NosMaterial>>>();
        assert_eq!(cursor.read(events).filter(|event| matches!(event, AssetEvent::Modified { id } if *id == made)).count(), 0);
        // The file comes (as the editor's watcher reads it again).
        picture(&dir, "late.png", 50);
        app.world().resource::<AssetServer>().reload("late.png");
        assert!(until(&mut app, |app| texture(app, wall).is_some()), "its texture once it's there");
        let late = app.world().resource::<AssetServer>().get_handle::<Image>("late.png").unwrap();
        assert_eq!(texture(&app, wall), Some(late.id()));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

