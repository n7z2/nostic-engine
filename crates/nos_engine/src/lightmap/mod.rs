//! Lightmaps: the light of a level's Baked lights per pixel, baked into a
//! texture for each static object, for per-pixel lighting (rule 6). Unreal:
//! Static lights, Build Lighting with Lightmass, and the level's built lighting
//! data (`MapBuildData`).
//!
//! * **Baked** by Build > Bake Lighting while the picture is lit per pixel
//!   ([`BakeLightmapsRequest`]), in the background as the vertex bake is
//!   ([`LightmapBuild`]): each object of [`StaticGeometry`] whose material is lit
//!   gets the direct light of every Baked and Both light of its Light groups, with
//!   soft shadows ([`baker`]), on its lightmap UVs: its model's own second UV set,
//!   or ones the engine makes ([`unwrap`]).
//! * **Kept** in a file beside the level's, `<level>.lightmaps`
//!   ([`lightmap_file`]), written as a bake ends (or, for a level not yet saved,
//!   as it's first saved) and read as the level opens, also by a game. Unreal:
//!   `<Map>_BuiltData`. An object knows its lightmap by where it is and its
//!   model's shape: one moved since, or whose model changed, has none until
//!   the next bake.
//! * **Shown** only per pixel ([`show_lightmaps`]): such an object shows a copy of
//!   its mesh with its place on the lightmaps as second UVs, every material has the
//!   lightmaps ([`NosMaterial::lightmaps`]), and the per-pixel shader leaves out the Baked lights' real-time
//!   light on it, and the diffuse part of Both lights' (their shiny spots stay),
//!   taking the lightmap's light instead (`nos_vertex_lit.wgsl`). Lit per
//!   vertex nothing of it is used, and nothing changes: the vertex colours bake
//!   ([`crate::bake`]) lights it.
//! * **Light probes** ([`baker::ProbeGrid`], Unreal: Volumetric Lightmap) are
//!   baked with them, in a grid over the level, and kept in the same file: shown
//!   per pixel as one of Bevy's irradiance volumes ([`show_light_probes`]), they
//!   give what has no lightmap (moving things) the light bounced off the level,
//!   in place of the share a light gives back from the room in real time, and
//!   the Baked lights' own light (Both lights' stays live on them).
//! * **Baked lights off the graphics card**: lit per pixel, a Baked light the
//!   file says was baked into them ([`find_baked_lights`], known by where it is
//!   and its shape, as an object knows its lightmap) has no real-time light and
//!   no shadow map ([`InLightmaps`]): what moves takes its light from the probes,
//!   and casts no shadow in it (as Unreal's Static lights), and volumetric fog
//!   takes it from them too. One the file doesn't name (no bake, a light added
//!   or moved since) is lit in real time as before, so nothing goes dark.
//!
//! * **Per object and per level**: an object's lightmap has the project's texels
//!   a metre (Project Settings > Rendering), or its own ([`LightmapResolution`],
//!   Unreal: Overridden Light Map Res), shown by the Lightmap Texels view mode;
//!   a Bake Bounds ([`BakeBounds`], Unreal: Lightmass Importance Volume) keeps
//!   the light probes and the bounce to where play is; what changed since the
//!   bake is counted ([`UnbakedLighting`], Unreal: "lighting needs to be rebuilt").
//!
//! The level's sun and ambient light aren't baked into lightmaps: time of day
//! moves them.

mod baker;
mod unwrap;

use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use bevy::{
    asset::RenderAssetUsages,
    pbr::{irradiance_volume::IrradianceVolume, LightProbe},
    image::ImageSampler,
    math::Affine3A,
    platform::collections::HashMap,
    prelude::*,
    image::ImageSamplerDescriptor,
    render::{
        mesh::Indices,
        render_resource::{Extent3d, TextureDimension, TextureFormat, TextureViewDescriptor, TextureViewDimension},
    },
};

pub use baker::SurfaceKey;
use baker::{bake_lightmaps, LightKey, LightmapInput, LightmapOutput, Page, PixelLamp, Placed, ProbeGrid};
pub use unwrap::{LEAST_RESOLUTION, MOST_RESOLUTION};

use crate::{
    demo::DemoFlicker,
    bake::{bake_vertex_lighting, BakeEnd, BakeJob, BakeProgress, BakeSettings, StaticGeometry, StaticScene},
    level::{CurrentLevel, LevelObject, ObjectKind, LEVEL_EXTENSION},
    project::ProjectSettings,
    look::LooksApplied,
    render::{
        lighting::{self, ActiveLightingMethod, InLightmaps, RealTimeLights},
        NosMaterial, NosPointLight, OnLightmap,
    },
    EngineMode,
};

/// The ending of a level's lightmaps file, beside its own ([`lightmap_file`]).
pub const LIGHTMAPS_EXTENSION: &str = "lightmaps";

pub struct LightmapPlugin;

impl Plugin for LightmapPlugin {
    fn build(&self, app: &mut App) {
        app.add_event::<BakeLightmapsRequest>()
            .init_resource::<LevelLightmaps>()
            .init_resource::<LightmapBuild>()
            .init_resource::<LightmapReport>()
            .init_resource::<BakeSettings>()
            .init_resource::<CurrentLevel>()
            .init_resource::<UnbakedLighting>()
            // After a changed look has made its mesh, which is what's lightmapped.
            .add_systems(
                Update,
                (follow_project, follow_level, bake_when_asked, show_lightmaps, give_materials_lightmaps, show_light_probes, find_baked_lights, find_unbaked)
                    .chain()
                    .after(LooksApplied)
                    .before(bake_vertex_lighting)
                    .before(RealTimeLights),
            );
    }
}

/// An object's own lightmap resolution, in texels a metre of what it's on, for
/// all its parts, in place of the project's (Project Settings > Rendering >
/// Lightmap Resolution): more for a floor whose baked shadows must be sharp,
/// fewer for something far off. Kept to [`LIGHTMAP_TEXELS`]; taken at the next
/// bake. Unreal: a Static Mesh Component's Overridden Light Map Res (texels
/// across the whole object, where ours are a metre's, as models here have many
/// parts).
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct LightmapResolution(pub f32);

/// The fewest and most texels a metre a lightmap may have ([`LightmapResolution`],
/// the project's).
pub const LIGHTMAP_TEXELS: (f32, f32) = (0.25, 256.0);

/// `texels` a metre kept within [`LIGHTMAP_TEXELS`] (NaN as the fewest).
pub fn clamp_lightmap_texels(texels: f32) -> f32 {
    if texels.is_nan() { LIGHTMAP_TEXELS.0 } else { texels.clamp(LIGHTMAP_TEXELS.0, LIGHTMAP_TEXELS.1) }
}

/// A box (an object's kind, its size turned and placed with the object) that the
/// lightmap bake keeps to where play is (Unreal: Lightmass Importance Volume): the
/// light probes fill only the Bake Bounds (all of them as one box), and only
/// what's in one gathers bounced light; outside them lightmaps have their direct
/// light alone. A level without one bakes everywhere. One is enough around the
/// rooms played in, so the woods outside don't take most of a bake's time.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct BakeBounds {
    /// Metres along its own axes.
    pub size: [f32; 3],
}

impl Default for BakeBounds {
    fn default() -> Self {
        Self { size: [10.0, 4.0, 10.0] }
    }
}

impl BakeBounds {
    /// From the box 1 across around the middle to the box this is where `at` puts it.
    pub(crate) fn affine(&self, at: &GlobalTransform) -> Affine3A {
        at.affine() * Affine3A::from_scale(Vec3::from(self.size).abs().max(Vec3::splat(0.01)))
    }
}

/// What changed since the level's lightmaps were baked, lit per pixel in the
/// editor, so the next Bake Lighting would make them otherwise (Unreal: "Lighting
/// needs to be rebuilt", `UWorld::NumLightingUnbuiltObjects`, which also counts
/// each mesh): static objects' parts (a model's meshes, a shape's one) with no
/// lightmap of their own (added, moved, another model or made static since, also
/// all of them before a first bake), or those baked that are gone, whichever are
/// more (one moved is both, counted once); Baked and Both lights
/// changed (colour, brightness, reach, Bounce...) since, and the more of those
/// added, moved or reshaped and those baked that are gone. Nothing lit per vertex,
/// while playing, or in a level with neither lightmaps nor lights to bake.
#[derive(Resource, Default, Clone, Copy, Debug, PartialEq, Eq)]
pub struct UnbakedLighting {
    /// Static objects' parts.
    pub parts: usize,
    pub lights: usize,
}

impl UnbakedLighting {
    /// Whether lighting needs baking again.
    pub fn needs_baking(&self) -> bool {
        self.parts > 0 || self.lights > 0
    }
}

/// Send this to bake the level's lightmaps (Build > Bake Lighting, lit per pixel).
#[derive(Event, Default, Clone, Copy)]
pub struct BakeLightmapsRequest;

/// What the last lightmap bake did, for whoever says so.
#[derive(Resource, Default, Clone, Debug)]
pub struct LightmapReport {
    /// Objects given a lightmap.
    pub objects: usize,
    /// Their texels that show part of them.
    pub texels: usize,
    /// Textures they're packed on.
    pub pages: usize,
    pub millis: f32,
}

/// The lightmap bake running, as [`crate::bake::LightingBuild`] is the vertex bake's.
#[derive(Resource, Default)]
pub struct LightmapBuild {
    /// With the level it's for ([`CurrentLevel::generation`]).
    job: Option<(BakeJob<LightmapOutput>, u32)>,
    /// How many bakes failed (the lightmaps stayed as they were).
    pub failures: u32,
}

impl LightmapBuild {
    /// Whether lightmaps are being baked now.
    pub fn is_running(&self) -> bool {
        self.job.is_some()
    }

    /// How far the running bake is, from 0 to 1.
    pub fn progress(&self) -> Option<f32> {
        self.job.as_ref().map(|(job, _)| job.progress.fraction())
    }

    /// How long the running bake has taken so far.
    pub fn running_for(&self) -> Option<Duration> {
        self.job.as_ref().map(|(job, _)| job.started.elapsed())
    }
}

/// The open level's lightmaps: baked, or read from its file.
#[derive(Resource, Default)]
pub struct LevelLightmaps {
    pages: Vec<Page>,
    /// All of them as one texture, a page in each layer, each layer as big as the
    /// biggest page (`side` across).
    texture: Option<Handle<Image>>,
    side: u32,
    placed: HashMap<SurfaceKey, Placed>,
    /// The keys of `placed` by their shape, to find one a little off.
    by_shape: HashMap<u64, Vec<SurfaceKey>>,
    probes: Option<ProbeGrid>,
    /// `probes` as Bevy's irradiance volumes have them ([`probe_image`]).
    probe_texture: Option<Handle<Image>>,
    /// The Baked lights whose own light `probes` hold.
    lights: Vec<LightKey>,
    /// Every light baked into them, and how its light looked ([`LightKey::look_of`]).
    lamps: Vec<(LightKey, u64)>,
    /// The static objects baked with no lightmap.
    others: Vec<SurfaceKey>,
    /// Of `lights`, `lamps` and `others`, which have each shape, to find one a little off.
    lights_by_shape: HashMap<u64, Vec<usize>>,
    lamps_by_shape: HashMap<u64, Vec<usize>>,
    others_by_shape: HashMap<u64, Vec<usize>>,
    /// The file is there but not read yet: lit per vertex they aren't needed.
    unread: bool,
    /// The level they're for ([`CurrentLevel::generation`]).
    generation: u32,
    /// The file they're in, once written or read.
    file: Option<PathBuf>,
    /// Goes up each time they change, so what shows them shows the new.
    version: u32,
    /// The level's saves seen ([`CurrentLevel::saves`]).
    saves: u32,
}

impl LevelLightmaps {
    /// How many objects have a lightmap.
    pub fn objects(&self) -> usize {
        self.placed.len()
    }

    /// The file they're kept in, if they are.
    pub fn file(&self) -> Option<&Path> {
        self.file.as_deref()
    }

    /// How many light probes were baked with them.
    pub fn light_probes(&self) -> usize {
        self.probes.as_ref().map_or(0, |grid| grid.light.len())
    }

    /// Bytes of texture they take, their light probes' too.
    pub fn bytes(&self) -> usize {
        (self.side * self.side * 4) as usize * self.pages.len() + self.light_probes() * 6 * 4
    }

    /// How many Baked lights are baked into them (the light probes hold their own light).
    pub fn baked_lights(&self) -> usize {
        self.lights.len()
    }

    /// Whether `light`, where `at` puts it, is one of the Baked lights baked into
    /// them: within [`NEAR`] of where it was, the same shape.
    fn holds_light(&self, light: &NosPointLight, at: &GlobalTransform) -> bool {
        if self.lights.is_empty() || LightKey::of(light, at).is_none() {
            return false;
        }
        let affine = at.affine();
        let now = LightKey::at(light, &affine);
        nearest(&self.lights_by_shape, now.shape, &affine, |i| self.lights[i].at).is_some()
    }

    /// The light baked as `light` where `at` puts it ([`LevelLightmaps::lamps`]):
    /// its place in `lamps`, and whether it looks as it did.
    fn baked_lamp(&self, light: &NosPointLight, at: &GlobalTransform) -> Option<(usize, bool)> {
        let affine = at.affine();
        let i = nearest(&self.lamps_by_shape, LightKey::at(light, &affine).shape, &affine, |i| self.lamps[i].0.at)?;
        Some((i, self.lamps[i].1 == LightKey::look_of(light)))
    }

    /// What an object showing `mesh` where `affine` puts it was baked as: its
    /// lightmap's key, or one of those baked with none.
    fn baked_as(&self, mesh: &Mesh, affine: &Affine3A) -> Option<SurfaceKey> {
        if let Some((key, _)) = self.place_of(mesh, affine) {
            return Some(key);
        }
        let shape = SurfaceKey::of(mesh, affine).shape;
        nearest(&self.others_by_shape, shape, affine, |i| self.others[i].at).map(|i| self.others[i])
    }

    /// Whether anything was baked.
    fn baked_any(&self) -> bool {
        !self.placed.is_empty() || !self.others.is_empty() || !self.lamps.is_empty()
    }

    fn replace(&mut self, (pages, placed, probes, lights, lamps, others): Lightmaps, images: &mut Assets<Image>) {
        self.side = pages.iter().map(|page| page.side).max().unwrap_or(0);
        self.texture = (!pages.is_empty()).then(|| images.add(image_of(&pages, self.side)));
        self.probe_texture = probes.as_ref().map(|grid| images.add(probe_image(grid)));
        self.probes = probes;
        self.lights_by_shape = by_shape(lights.iter().map(|key| key.shape));
        self.lamps_by_shape = by_shape(lamps.iter().map(|(key, _)| key.shape));
        self.others_by_shape = by_shape(others.iter().map(|key| key.shape));
        (self.lights, self.lamps, self.others) = (lights, lamps, others);
        self.pages = pages;
        self.placed = placed.into_iter().collect();
        self.by_shape = default();
        let mut keys: Vec<SurfaceKey> = self.placed.keys().copied().collect();
        keys.sort_unstable();
        for key in keys {
            self.by_shape.entry(key.shape).or_default().push(key);
        }
        self.unread = false;
        self.version += 1;
    }

    /// The lightmap of an object showing `mesh` where `affine` puts it, and the key
    /// it was baked with: baked just there, or the nearest baked within [`NEAR`] of
    /// it (a rotation written to a level and read back, or typed in, needn't come
    /// out the same to the last bit).
    fn place_of(&self, mesh: &Mesh, affine: &Affine3A) -> Option<(SurfaceKey, Placed)> {
        let key = SurfaceKey::of(mesh, affine);
        if let Some(place) = self.placed.get(&key) {
            return Some((key, *place));
        }
        let at = affine.to_cols_array();
        let off = |key: &SurfaceKey| key.at.iter().zip(at).map(|(bits, now)| (f32::from_bits(*bits) - now).abs()).fold(0.0, f32::max);
        let (_, nearest) = self.by_shape.get(&key.shape)?.iter().map(|key| (off(key), key)).filter(|(off, _)| *off <= NEAR).min_by(|a, b| a.0.total_cmp(&b.0))?;
        Some((*nearest, *self.placed.get(nearest)?))
    }

    fn clear(&mut self) {
        if self.baked_any() || !self.pages.is_empty() || self.probes.is_some() || !self.lights.is_empty() {
            (self.pages, self.placed, self.by_shape, self.texture, self.side) = (Vec::new(), default(), default(), None, 0);
            (self.probes, self.probe_texture, self.lights, self.lamps, self.others) = (None, None, Vec::new(), Vec::new(), Vec::new());
            (self.lights_by_shape, self.lamps_by_shape, self.others_by_shape) = default();
            self.version += 1;
        }
        (self.file, self.unread) = (None, false);
    }
}

/// How far (in metres, or of a turn's matrix) an object may be from where it was
/// baked and still be shown its lightmap: far less than a texel.
const NEAR: f32 = 1e-4;

/// Each shape of `shapes` and where in them it is.
fn by_shape(shapes: impl Iterator<Item = u64>) -> HashMap<u64, Vec<usize>> {
    let mut by: HashMap<u64, Vec<usize>> = default();
    for (i, shape) in shapes.enumerate() {
        by.entry(shape).or_default().push(i);
    }
    by
}

/// Of those of `shape` in `by` (where each was is `at`), the nearest within
/// [`NEAR`] of where `affine` puts it.
fn nearest(by: &HashMap<u64, Vec<usize>>, shape: u64, affine: &Affine3A, at: impl Fn(usize) -> [u32; 12]) -> Option<usize> {
    let now = affine.to_cols_array();
    let off = |i: usize| at(i).iter().zip(now).map(|(bits, now)| (f32::from_bits(*bits) - now).abs()).fold(0.0, f32::max);
    by.get(&shape)?.iter().map(|i| (off(*i), *i)).filter(|(off, _)| *off <= NEAR).min_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, i)| i)
}

/// The most pages a level's lightmaps may take: a bake that needs more fails, a
/// file with more isn't read.
const MOST_PAGES: usize = 64;

/// The pages of lightmaps as one texture, a page in each layer `side` across (a
/// smaller page in its top left): filtered smoothly, whatever the project's
/// textures are (their sharp pixels are a look; a lightmap's aren't).
fn image_of(pages: &[Page], side: u32) -> Image {
    let size = Extent3d { width: side, height: side, depth_or_array_layers: pages.len() as u32 };
    let mut texels = vec![0u32; (side * side) as usize * pages.len()];
    for (layer, page) in pages.iter().enumerate() {
        let start = layer * (side * side) as usize;
        for (y, row) in page.texels.chunks_exact(page.side as usize).enumerate() {
            let at = start + y * side as usize;
            texels[at..at + row.len()].copy_from_slice(row);
        }
    }
    let bytes = texels.iter().flat_map(|t| t.to_le_bytes()).collect();
    let mut image = Image::new(size, TextureDimension::D2, bytes, TextureFormat::Rgb9e5Ufloat, RenderAssetUsages::RENDER_WORLD);
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor::linear());
    // An array even with one page, as the shader reads it.
    image.texture_view_descriptor = Some(TextureViewDescriptor { dimension: Some(TextureViewDimension::D2Array), ..default() });
    image
}

/// Light probes as one of Bevy's irradiance volumes has them: a 3D texture as wide
/// as the grid, twice as high (a probe's light facing each way along y, then the
/// other) and three times as deep (facing along x, then y, then z), filtered
/// smoothly. Which half is which is as Bevy's shader reads it
/// (`irradiance_volume.wgsl`: facing less than 0 in the second).
fn probe_image(grid: &ProbeGrid) -> Image {
    let UVec3 { x, y, z } = grid.count;
    let size = Extent3d { width: x, height: 2 * y, depth_or_array_layers: 3 * z };
    let mut texels = vec![0u32; (x * y * z * 6) as usize];
    for (i, light) in grid.light.iter().enumerate() {
        let (px, py, pz) = (i as u32 % x, i as u32 / x % y, i as u32 / (x * y));
        for axis in 0..3 {
            for negative in [false, true] {
                let (t, p) = (py + if negative { y } else { 0 }, pz + axis * z);
                texels[(p * x * 2 * y + t * x + px) as usize] = light[axis as usize * 2 + usize::from(negative)];
            }
        }
    }
    let bytes = texels.iter().flat_map(|t| t.to_le_bytes()).collect();
    let mut image = Image::new(size, TextureDimension::D3, bytes, TextureFormat::Rgb9e5Ufloat, RenderAssetUsages::RENDER_WORLD);
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor::linear());
    image
}

/// The level's light probes, shown: the grid as one of Bevy's irradiance volumes.
#[derive(Component)]
struct ShownLightProbes {
    version: u32,
}

/// Lit per pixel, shows the level's light probes, if it has any, as one of Bevy's
/// irradiance volumes filling their grid (Bevy: `IrradianceVolume`, Unreal:
/// Volumetric Lightmap), which light what has no lightmap; none otherwise. It
/// gives no light to what has a lightmap (that's in it) and is as bright as the
/// lightmaps, so the per-pixel shader takes it as their light
/// (`nos_vertex_lit.wgsl`).
fn show_light_probes(
    mut commands: Commands,
    lightmaps: Res<LevelLightmaps>,
    method: Option<Res<ActiveLightingMethod>>,
    shown: Query<(Entity, &ShownLightProbes)>,
) {
    let wanted = lightmaps.probes.as_ref().zip(lightmaps.probe_texture.clone()).filter(|_| lighting::per_pixel(method));
    let mut have = shown.iter();
    match (have.next(), wanted) {
        (Some((_, shown)), Some(_)) if shown.version == lightmaps.version => {}
        (old, Some((grid, voxels))) => {
            if let Some((entity, _)) = old {
                commands.entity(entity).despawn();
            }
            let place = Transform::from_translation(grid.corner + grid.size() / 2.0).with_scale(grid.size());
            let volume = IrradianceVolume { voxels, intensity: 1.0, affects_lightmapped_meshes: false };
            commands.spawn((Name::new("Light probes (baked)"), ShownLightProbes { version: lightmaps.version }, LightProbe, volume, place));
        }
        (Some((entity, _)), None) => commands.entity(entity).despawn(),
        (None, None) => {}
    }
    for (entity, _) in have {
        commands.entity(entity).despawn();
    }
}

/// The file a level's lightmaps are kept in: beside its own, `Hall.level.ron`'s
/// in `Hall.lightmaps`.
pub fn lightmap_file(level: &Path) -> PathBuf {
    let name = level.file_name().and_then(|n| n.to_str()).unwrap_or("Level");
    let stem = name.strip_suffix(&format!(".{LEVEL_EXTENSION}")).unwrap_or(name);
    level.with_file_name(format!("{stem}.{LIGHTMAPS_EXTENSION}"))
}

/// The name of the level a lightmaps file named `name` is beside
/// ([`lightmap_file`]): `Hall.lightmaps`'s is `Hall.level.ron`. `None` for a file
/// that isn't a lightmaps file.
pub fn level_of_lightmap_file(name: &str) -> Option<String> {
    let stem = name.strip_suffix(&format!(".{LIGHTMAPS_EXTENSION}")).filter(|stem| !stem.is_empty())?;
    Some(format!("{stem}.{LEVEL_EXTENSION}"))
}

/// An object showing its lightmap: the mesh it had, the copy of it it shows (with
/// its place on the lightmaps as second UVs), and the lightmaps' version it shows.
#[derive(Component, Clone, Debug)]
pub(crate) struct Lightmapped {
    original: Handle<Mesh>,
    shown: AssetId<Mesh>,
    version: u32,
}

impl Lightmapped {
    /// The mesh an object showing `shown` is baked and known by: the one it had
    /// before showing its lightmap, else `shown` itself (something else gave it
    /// another since).
    pub(crate) fn original_of(&self, shown: &Handle<Mesh>) -> Handle<Mesh> {
        if self.shows(shown) { self.original.clone() } else { shown.clone() }
    }

    /// Whether the object still shows the mesh it was given for its lightmap.
    pub(crate) fn shows(&self, shown: &Handle<Mesh>) -> bool {
        self.shown == shown.id()
    }

    /// As it is, but having had `mesh` (the vertex bake's light put on it meanwhile).
    pub(crate) fn having(self, mesh: Handle<Mesh>) -> Self {
        Self { original: mesh, ..self }
    }

    #[cfg(test)]
    pub(crate) fn for_test(original: Handle<Mesh>, shown: AssetId<Mesh>) -> Self {
        Self { original, shown, version: 0 }
    }

    #[cfg(test)]
    pub(crate) fn had(&self) -> &Handle<Mesh> {
        &self.original
    }

    fn original(lightmapped: Option<&Self>, shown: &Handle<Mesh>) -> Handle<Mesh> {
        lightmapped.map_or_else(|| shown.clone(), |l| l.original_of(shown))
    }
}

/// Takes the project's lightmap texels a metre (Project Settings > Rendering)
/// into the bake's settings as they change.
fn follow_project(project: Option<Res<ProjectSettings>>, mut settings: ResMut<BakeSettings>) {
    let Some(project) = project.filter(|p| p.is_changed()) else { return };
    let texels = clamp_lightmap_texels(project.rendering.lightmap_texels_per_metre);
    if settings.lightmap_texels_per_metre != texels {
        settings.lightmap_texels_per_metre = texels;
    }
}

/// Drops the lightmaps of a level that's gone and reads those of one that opens
/// (once it's lit per pixel: lit per vertex they'd take memory for nothing);
/// writes them beside a level saved where they aren't yet.
fn follow_level(
    current: Res<CurrentLevel>,
    method: Option<Res<ActiveLightingMethod>>,
    mut lightmaps: ResMut<LevelLightmaps>,
    mut images: ResMut<Assets<Image>>,
    mut build: ResMut<LightmapBuild>,
) {
    if current.is_changed() && current.generation != lightmaps.generation {
        lightmaps.clear();
        lightmaps.generation = current.generation;
        lightmaps.saves = current.saves;
        if build.job.as_ref().is_some_and(|(_, of)| *of != current.generation) {
            build.job = None;
        }
        // Read when they're shown (below).
        if let Some(file) = current.path.as_deref().map(lightmap_file).filter(|file| file.exists()) {
            (lightmaps.file, lightmaps.unread) = (Some(file), true);
        }
    } else if current.is_changed() && std::mem::replace(&mut lightmaps.saves, current.saves) != current.saves {
        if let Some(file) = current.path.as_deref().map(lightmap_file).filter(|file| lightmaps.file.as_ref() != Some(file)) {
            // Saved somewhere else: they go there too.
            if lightmaps.unread {
                read_lightmaps(&mut lightmaps, &mut images);
            }
            if !lightmaps.placed.is_empty() {
                write_lightmaps(&mut lightmaps, file);
            }
        }
    }
    if lightmaps.unread && lighting::per_pixel(method) {
        read_lightmaps(&mut lightmaps, &mut images);
    }
}

/// Reads the level's lightmaps from their file.
fn read_lightmaps(lightmaps: &mut LevelLightmaps, images: &mut Assets<Image>) {
    lightmaps.unread = false;
    let Some(file) = lightmaps.file.clone() else { return };
    match std::fs::read(&file).map_err(|e| e.to_string()).and_then(|bytes| from_bytes(&bytes)) {
        Ok(read) => lightmaps.replace(read, images),
        Err(why) => {
            warn!("{}: lightmaps not read ({why}): the Baked lights light it in real time until baked again", file.display());
            lightmaps.file = None;
        }
    }
}

fn write_lightmaps(lightmaps: &mut LevelLightmaps, file: PathBuf) {
    let pages: Vec<&Page> = lightmaps.pages.iter().collect();
    let mut placed: Vec<(&SurfaceKey, &Placed)> = lightmaps.placed.iter().collect();
    placed.sort_by_key(|(key, _)| **key);
    let baked = Baked { lights: &lightmaps.lights, lamps: &lightmaps.lamps, others: &lightmaps.others };
    match write_safely(&file, &to_bytes(&pages, &placed, lightmaps.probes.as_ref(), baked)) {
        Ok(()) => {
            info!("Wrote the lightmaps to {}", file.display());
            lightmaps.file = Some(file);
        }
        Err(why) => error!("The lightmaps weren't written: {why}"),
    }
}

/// Writes `bytes` next to `path` first, so a crash halfway leaves the old file.
fn write_safely(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let mut new = path.as_os_str().to_owned();
    new.push(".new");
    let new = PathBuf::from(new);
    std::fs::write(&new, bytes).and_then(|()| std::fs::rename(&new, path)).map_err(|e| {
        let _ = std::fs::remove_file(&new);
        format!("{}: {e}", path.display())
    })
}

/// A light as it's baked: one that flickers at its steady brightness (its
/// flicker changes its brightness every frame, also while editing).
fn as_baked<'a>(light: &'a NosPointLight, flicker: Option<&DemoFlicker>) -> std::borrow::Cow<'a, NosPointLight> {
    match flicker {
        Some(flicker) => std::borrow::Cow::Owned(NosPointLight { intensity: flicker.base_intensity, ..light.clone() }),
        None => std::borrow::Cow::Borrowed(light),
    }
}

/// Starts a lightmap bake when one is asked for (dropping one still running), and
/// keeps its lightmaps when it's done, written beside the level if it has a file.
#[allow(clippy::too_many_arguments)]
fn bake_when_asked(
    mut requests: EventReader<BakeLightmapsRequest>,
    scene: StaticScene,
    lightmapped: Query<&Lightmapped>,
    lights: Query<(&NosPointLight, &GlobalTransform, Option<&DemoFlicker>)>,
    (resolutions, parents, volumes): (Query<&LightmapResolution>, Query<&ChildOf>, Query<(&LevelObject, &GlobalTransform)>),
    settings: Res<BakeSettings>,
    current: Res<CurrentLevel>,
    mut build: ResMut<LightmapBuild>,
    mut commands: Commands,
) {
    let mut ended = None;
    if !requests.is_empty() {
        requests.clear();
        let (mut surfaces, shading) = scene.take(|entity, shown| Lightmapped::original(lightmapped.get(entity).ok(), shown));
        for surface in &mut surfaces {
            // Its own, or its object's (a model's parts have their object's).
            let mut at = Some(surface.entity);
            while let Some(entity) = at {
                if let Ok(own) = resolutions.get(entity) {
                    surface.lightmap_texels = Some(clamp_lightmap_texels(own.0));
                    break;
                }
                at = parents.get(entity).ok().map(ChildOf::parent);
            }
        }
        let lamps = lights.iter().filter_map(|(light, at, flicker)| PixelLamp::new(&as_baked(light, flicker), at, &settings)).collect();
        let bounds = volumes.iter().filter_map(|(object, at)| match &object.0 {
            ObjectKind::BakeBounds(bounds) => Some(bounds.affine(at)),
            _ => None,
        });
        let input = LightmapInput { surfaces, shading, lamps, settings: settings.clone(), bounds: bounds.collect() };
        // The newest wins.
        build.job = None;
        if settings.in_background {
            // Counted once its texels are known.
            build.job = Some((BakeJob::run(1, move |progress| bake_lightmaps(input, progress)), current.generation));
        } else {
            let (started, progress) = (Instant::now(), BakeProgress::new(0));
            ended = Some((BakeEnd::Baked(bake_lightmaps(input, &progress).expect("not dropped")), started));
        }
    }
    let ended = ended.or_else(|| build.job.as_ref().and_then(|(job, _)| Some((job.take_end()?, job.started))));
    let Some((end, started)) = ended else { return };
    build.job = None;
    let BakeEnd::Baked(output) = end else {
        build.failures += 1;
        error!("Baking the lightmaps failed: they're as they were");
        return;
    };
    if output.pages.len() > MOST_PAGES {
        build.failures += 1;
        error!(
            "The lightmaps would need {} textures, more than {MOST_PAGES}: they're as they were. Give them fewer texels a metre",
            output.pages.len()
        );
        return;
    }
    let report = LightmapReport { objects: output.placed.len(), texels: output.texels, pages: output.pages.len(), millis: started.elapsed().as_secs_f32() * 1000.0 };
    let probes = output.probes.as_ref().map_or_else(
        || "no light probes".to_string(),
        |g| format!("{} light probes {} m apart, with the light of {} Baked lights", g.light.len(), g.spacing, output.lights.len()),
    );
    info!(
        "Baked lightmaps: {} objects, {} texels on {} textures, {probes}, in {:.1} ms",
        report.objects, report.texels, report.pages, report.millis
    );
    debug!("Baked lightmaps' fingerprint: {:016x}", output.fingerprint);
    let file = current.path.as_deref().map(lightmap_file);
    commands.queue(move |world: &mut World| {
        *world.resource_mut::<LightmapReport>() = report;
        world.resource_scope(|world, mut lightmaps: Mut<LevelLightmaps>| {
            let baked = (output.pages, output.placed, output.probes, output.lights, output.lamps, output.others);
            lightmaps.replace(baked, &mut world.resource_mut::<Assets<Image>>());
            lightmaps.file = None;
            if let Some(file) = file {
                write_lightmaps(&mut lightmaps, file);
            }
        });
    });
}

/// Lit per pixel, gives each static object that has a lightmap a copy of its mesh
/// whose second UVs are where on its page it is, with its page ([`OnLightmap`]),
/// and puts back the mesh it had on one that no longer has (moved, made movable, a
/// model changed, the lightmaps gone) or when lit per vertex. Bevy's own
/// `Lightmap` isn't used: Bevy 0.16 loses count of its lightmaps as objects that
/// had one go, and then stops.
#[allow(clippy::type_complexity)]
pub(crate) fn show_lightmaps(
    mut commands: Commands,
    lightmaps: Res<LevelLightmaps>,
    method: Option<Res<ActiveLightingMethod>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut objects: ParamSet<(
        Query<(Entity, &mut Mesh3d, &GlobalTransform, Option<&Lightmapped>, Option<&OnLightmap>, Has<StaticGeometry>)>,
        Query<Entity, (With<StaticGeometry>, Or<(Changed<GlobalTransform>, Changed<Mesh3d>, Added<StaticGeometry>)>)>,
    )>,
    shown: Query<(Entity, &Lightmapped)>,
    mut no_longer_static: RemovedComponents<StaticGeometry>,
    (mut seen, mut told): (Local<(bool, u32)>, Local<usize>),
) {
    let per_pixel = lighting::per_pixel(method);
    let wanted = per_pixel && !lightmaps.placed.is_empty();
    // How many show theirs (as of last frame), said as it changes: one that
    // doesn't falls back to real-time light, which looks about the same.
    let showing = if wanted { shown.iter().count() } else { 0 };
    if std::mem::replace(&mut *told, showing) != showing && wanted {
        info!("Lightmaps shown on {showing} of the {} objects baked", lightmaps.placed.len());
    }
    let now = (per_pixel, lightmaps.version);
    let mut todo: Vec<Entity> = if std::mem::replace(&mut *seen, now) != now {
        objects.p0().iter().filter(|(_, _, _, lightmapped, _, is_static)| *is_static || lightmapped.is_some()).map(|(e, ..)| e).collect()
    } else {
        let waiting = shown.iter().filter(|(_, l)| l.version != lightmaps.version).map(|(e, _)| e);
        objects.p1().iter().chain(no_longer_static.read()).chain(waiting).collect()
    };
    todo.sort_unstable();
    todo.dedup();
    let side = lightmaps.side as f32;
    let mut objects = objects.p0();
    for entity in todo {
        let Ok((_, mut mesh3d, at, lightmapped, on, is_static)) = objects.get_mut(entity) else { continue };
        if lightmapped.is_some_and(|l| l.shows(&mesh3d.0) && l.version == lightmaps.version) && on.is_some() {
            // As it is, unless it moved or was made movable.
            let affine = at.affine();
            let original = Lightmapped::original(lightmapped, &mesh3d.0);
            let still = wanted && is_static && meshes.get(&original).is_some_and(|mesh| lightmaps.place_of(mesh, &affine).is_some());
            if still {
                continue;
            }
        }
        let original = Lightmapped::original(lightmapped, &mesh3d.0);
        let affine = at.affine();
        let found = (wanted && is_static)
            .then(|| meshes.get(&original).and_then(|mesh| lightmaps.place_of(mesh, &affine)))
            .flatten()
            .filter(|(_, place)| place.page <= u32::from(u8::MAX) && (place.page as usize) < lightmaps.pages.len());
        let place = found.map(|(_, place)| place);
        let shown_mesh = found.and_then(|(baked_as, place)| {
            // Its UVs as they were made for it, at the scale it was baked at.
            let scale = baked_as.affine().to_scale_rotation_translation().0;
            let mesh = meshes.get(&original)?;
            let unwrapped = unwrap::unwrap_again(mesh, scale, place.resolution, place.texels_per_metre)?;
            let mut copy = mesh.clone();
            copy.duplicate_vertices();
            if copy.count_vertices() != unwrapped.corners.len() {
                return None; // corners of no triangle
            }
            // Its triangles listed again (`duplicate_vertices` leaves none), as
            // what's made from its mesh needs them: its collision as play starts.
            copy.insert_indices(Indices::U32((0..unwrapped.corners.len() as u32).collect()));
            // Where on the page, which is `side` across (a smaller one in its corner).
            let corner = place.corner.as_vec2();
            let on_page = unwrapped.corners.iter().map(|uv| ((corner + *uv * place.resolution as f32) / side).to_array());
            copy.insert_attribute(Mesh::ATTRIBUTE_UV_1, on_page.collect::<Vec<_>>());
            Some(meshes.add(copy))
        });
        let (Some(place), Some(shown_mesh)) = (place, shown_mesh) else {
            if lightmapped.is_some() {
                mesh3d.0 = original;
                commands.entity(entity).remove::<(Lightmapped, OnLightmap)>();
            }
            continue;
        };
        mesh3d.0 = shown_mesh.clone();
        let lightmapped = Lightmapped { original, shown: shown_mesh.id(), version: lightmaps.version };
        commands.entity(entity).insert((lightmapped, OnLightmap(place.page as u8)));
    }
}

/// Gives every material the level's lightmaps while they're shown (lit per pixel),
/// none otherwise.
fn give_materials_lightmaps(lightmaps: Res<LevelLightmaps>, method: Option<Res<ActiveLightingMethod>>, mut materials: ResMut<Assets<NosMaterial>>) {
    let wanted = lightmaps.texture.clone().filter(|_| lighting::per_pixel(method));
    let stale: Vec<AssetId<NosMaterial>> = materials.iter().filter(|(_, m)| m.lightmaps != wanted).map(|(id, _)| id).collect();
    for id in stale {
        if let Some(material) = materials.get_mut(id) {
            material.lightmaps = wanted.clone();
        }
    }
}

/// Lit per pixel, marks each Baked light whose own light is in the level's
/// lightmaps and light probes ([`InLightmaps`]), so it gets no real-time light or
/// shadow map: one the lightmaps file names ([`LevelLightmaps::holds_light`]),
/// still Baked and in group 1 alone. While playing, one marked stays so as long
/// as it's Baked, whatever game code does to it (its light stays as baked, as lit
/// per vertex); in the editor one moved, or made another shape, is lit in real
/// time again until the next bake. None lit per vertex, or with no lights baked.
fn find_baked_lights(
    mut commands: Commands,
    lightmaps: Res<LevelLightmaps>,
    method: Option<Res<ActiveLightingMethod>>,
    mode: Option<Res<State<EngineMode>>>,
    lights: Query<(Entity, &NosPointLight, &GlobalTransform, Option<&InLightmaps>)>,
) {
    let per_pixel = lighting::per_pixel(method);
    let playing = mode.is_some_and(|mode| *mode.get() == EngineMode::Playing);
    for (entity, light, at, marked) in &lights {
        let stays = playing && light.mode == crate::render::LightMobility::Baked && marked.is_some_and(|m| m.version == lightmaps.version);
        let wanted = per_pixel && (stays || lightmaps.holds_light(light, at));
        let now = InLightmaps { version: lightmaps.version };
        if wanted && marked != Some(&now) {
            commands.entity(entity).insert(now);
        } else if !wanted && marked.is_some() {
            commands.entity(entity).remove::<InLightmaps>();
        }
    }
}

/// What [`find_unbaked`] knows of the level's static objects: of each, what it
/// was baked as (`None`: as nothing), those whose mesh isn't loaded yet, for the
/// lightmaps of `version`.
#[derive(Default)]
struct UnbakedObjects {
    version: Option<u32>,
    of: HashMap<Entity, Option<SurfaceKey>>,
    waiting: Vec<Entity>,
    count: usize,
}

/// Counts what changed since the lightmaps were baked ([`UnbakedLighting`]), lit
/// per pixel in the editor: each static object is looked at again only as it
/// moves, changes model, becomes static or not, or the lightmaps change; the
/// Baked and Both lights every frame (each found by its shape).
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn find_unbaked(
    lightmaps: Res<LevelLightmaps>,
    method: Option<Res<ActiveLightingMethod>>,
    mode: Option<Res<State<EngineMode>>>,
    meshes: Res<Assets<Mesh>>,
    objects: Query<(&Mesh3d, &GlobalTransform, Option<&Lightmapped>), With<StaticGeometry>>,
    // (Its lightmap's copy shown: known by the mesh it had.)
    changed: Query<Entity, (With<StaticGeometry>, Or<(Changed<GlobalTransform>, Changed<Mesh3d>, Added<StaticGeometry>, Changed<Lightmapped>)>)>,
    all: Query<Entity, (With<StaticGeometry>, With<Mesh3d>)>,
    mut no_longer_static: RemovedComponents<StaticGeometry>,
    lights: Query<(&NosPointLight, &GlobalTransform, Option<&DemoFlicker>)>,
    mut known: Local<UnbakedObjects>,
    mut unbaked: ResMut<UnbakedLighting>,
) {
    let editing = mode.is_none_or(|mode| *mode.get() == EngineMode::Editing);
    let gone: Vec<Entity> = no_longer_static.read().collect();
    let to_bake = lights.iter().any(|(light, ..)| light.mode != crate::render::LightMobility::Dynamic);
    if !(lighting::per_pixel(method) && editing && (to_bake || lightmaps.baked_any())) {
        *known = default();
        unbaked.set_if_neq(default());
        return;
    }
    let todo: Vec<Entity> = if known.version != Some(lightmaps.version) {
        (known.version, known.of) = (Some(lightmaps.version), default());
        all.iter().collect()
    } else {
        let waiting = std::mem::take(&mut known.waiting);
        changed.iter().chain(gone).chain(waiting).collect()
    };
    if !todo.is_empty() {
        for entity in todo {
            let Ok((mesh3d, at, lightmapped)) = objects.get(entity) else {
                known.of.remove(&entity);
                continue;
            };
            let Some(mesh) = meshes.get(&Lightmapped::original(lightmapped, &mesh3d.0)) else {
                known.waiting.push(entity);
                continue;
            };
            let baked_as = lightmaps.baked_as(mesh, &at.affine());
            known.of.insert(entity, baked_as);
        }
        known.waiting.sort_unstable();
        known.waiting.dedup();
        // Those with nothing baked, or those baked that nothing is now, whichever
        // is more: one moved is both, and counts once (one taken away and another
        // added count once too: they can't be told apart from a move).
        let found: bevy::platform::collections::HashSet<SurfaceKey> = known.of.values().flatten().copied().collect();
        let baked = lightmaps.placed.len() + lightmaps.others.len();
        let not_baked = known.of.values().filter(|key| key.is_none()).count();
        known.count = not_baked.max(baked.saturating_sub(found.len()));
    }
    // Lights changed where they were baked, and as for objects the more of those
    // not baked and those baked not found.
    let mut matched = vec![false; lightmaps.lamps.len()];
    let (mut changed_lights, mut not_baked) = (0, 0);
    for (light, at, flicker) in &lights {
        if light.mode == crate::render::LightMobility::Dynamic {
            continue;
        }
        match lightmaps.baked_lamp(&as_baked(light, flicker), at) {
            Some((i, same)) if !matched[i] => {
                matched[i] = true;
                changed_lights += usize::from(!same);
            }
            _ => not_baked += 1,
        }
    }
    let gone = matched.iter().filter(|m| !**m).count();
    let now = UnbakedLighting { parts: known.count, lights: changed_lights + not_baked.max(gone) };
    unbaked.set_if_neq(now);
}

// ---------------------------------------------------------------------------
// The file
// ---------------------------------------------------------------------------

const MAGIC: &[u8; 8] = b"NOSLMAPS";
/// 2: with light probes; 3: with the Baked lights whose own light they hold
/// (a 2 is still read, as holding none); 4: with every light baked and how it
/// looked, and the static objects baked with no lightmap, to know what changed
/// since (a 3 is still read, as naming none of them).
const FILE_VERSION: u32 = 4;
/// The most objects baked with no lightmap a file may name.
const MOST_OTHERS: u32 = 1 << 20;
/// The most Baked lights a file may name.
const MOST_LIGHTS: u32 = 65_536;

/// What a bake names besides its pages, objects and probes.
#[derive(Clone, Copy)]
struct Baked<'a> {
    lights: &'a [LightKey],
    lamps: &'a [(LightKey, u64)],
    others: &'a [SurfaceKey],
}

/// A level's lightmaps as their file has them: little-endian, the pages (side,
/// then their texels), then where each object's is, then the light probes (how
/// many along x, y and z, 0 for none; the grid's corner and spacing; each probe's
/// six lights), then the Baked lights whose own light the probes hold (how many,
/// then where each was and its shape), then every light baked (how many, then
/// where, its shape and its look), then the objects baked with no lightmap (how
/// many, then where and their shape).
fn to_bytes(pages: &[&Page], placed: &[(&SurfaceKey, &Placed)], probes: Option<&ProbeGrid>, baked: Baked) -> Vec<u8> {
    let Baked { lights, lamps, others } = baked;
    let mut bytes = MAGIC.to_vec();
    let put = |value: u32, bytes: &mut Vec<u8>| bytes.extend(value.to_le_bytes());
    put(FILE_VERSION, &mut bytes);
    put(pages.len() as u32, &mut bytes);
    for page in pages {
        put(page.side, &mut bytes);
        for texel in &page.texels {
            put(*texel, &mut bytes);
        }
    }
    put(placed.len() as u32, &mut bytes);
    for (key, at) in placed {
        for bits in key.at {
            put(bits, &mut bytes);
        }
        bytes.extend(key.shape.to_le_bytes());
        for value in [at.page, at.corner.x, at.corner.y, at.resolution, at.texels_per_metre.to_bits()] {
            put(value, &mut bytes);
        }
    }
    match probes {
        Some(grid) => {
            for value in grid.count.to_array().into_iter().chain(grid.corner.to_array().map(f32::to_bits)).chain([grid.spacing.to_bits()]) {
                put(value, &mut bytes);
            }
            for light in grid.light.iter().flatten() {
                put(*light, &mut bytes);
            }
        }
        None => (0..3).for_each(|_| put(0, &mut bytes)),
    }
    let put_key = |at: [u32; 12], shape: u64, bytes: &mut Vec<u8>| {
        for bits in at {
            put(bits, bytes);
        }
        bytes.extend(shape.to_le_bytes());
    };
    put(lights.len() as u32, &mut bytes);
    for key in lights {
        put_key(key.at, key.shape, &mut bytes);
    }
    put(lamps.len() as u32, &mut bytes);
    for (key, look) in lamps {
        put_key(key.at, key.shape, &mut bytes);
        bytes.extend(look.to_le_bytes());
    }
    put(others.len() as u32, &mut bytes);
    for key in others {
        put_key(key.at, key.shape, &mut bytes);
    }
    bytes
}

/// What a lightmaps file holds.
type Lightmaps = (Vec<Page>, Vec<(SurfaceKey, Placed)>, Option<ProbeGrid>, Vec<LightKey>, Vec<(LightKey, u64)>, Vec<SurfaceKey>);

/// [`to_bytes`] read back, every number checked: a file that isn't one, or that
/// says anything it can't, is refused whole.
fn from_bytes(bytes: &[u8]) -> Result<Lightmaps, String> {
    let mut at = 0usize;
    let mut take = |count: usize| -> Result<&[u8], String> {
        let slice = bytes.get(at..at.checked_add(count).ok_or("too long")?).ok_or("it ends too soon")?;
        at += count;
        Ok(slice)
    };
    if take(8)? != MAGIC {
        return Err("not a lightmaps file".into());
    }
    let mut number = || -> Result<u32, String> { Ok(u32::from_le_bytes(take(4)?.try_into().expect("four"))) };
    let version = number()?;
    if !(2..=FILE_VERSION).contains(&version) {
        return Err(format!("made by another version of the engine ({version})"));
    }
    let count = number()?;
    if count as usize > MOST_PAGES {
        return Err(format!("{count} pages"));
    }
    let mut pages = Vec::new();
    for _ in 0..count {
        let side = number()?;
        if !(1..=baker::MOST_PAGE).contains(&side) {
            return Err(format!("a page {side} across"));
        }
        let texels = (0..side * side).map(|_| number()).collect::<Result<Vec<u32>, String>>()?;
        pages.push(Page { side, texels });
    }
    let count = number()?;
    let mut placed = Vec::new();
    for _ in 0..count {
        let mut key = SurfaceKey { at: [0; 12], shape: 0 };
        for bits in &mut key.at {
            *bits = number()?;
        }
        key.shape = u64::from(number()?) | u64::from(number()?) << 32;
        let [page, x, y, resolution, per_metre] = [number()?, number()?, number()?, number()?, number()?];
        let place = Placed { page, corner: UVec2::new(x, y), resolution, texels_per_metre: f32::from_bits(per_metre) };
        let fits = pages.get(page as usize).is_some_and(|p| x.checked_add(resolution).is_some_and(|e| e <= p.side) && y.checked_add(resolution).is_some_and(|e| e <= p.side));
        if !fits || !(LEAST_RESOLUTION..=baker::MOST_PAGE).contains(&resolution) || !place.texels_per_metre.is_finite() || place.texels_per_metre < 0.0 {
            return Err("an object's lightmap off its page".into());
        }
        placed.push((key, place));
    }
    let count = UVec3::new(number()?, number()?, number()?);
    let probes = if count == UVec3::ZERO {
        None
    } else {
        let probes = u64::from(count.x) * u64::from(count.y) * u64::from(count.z);
        if count.min_element() == 0 || count.max_element() > baker::MOST_PROBES_ACROSS || probes > u64::from(baker::MOST_PROBES) {
            return Err(format!("a grid of {count} light probes"));
        }
        let corner = Vec3::new(f32::from_bits(number()?), f32::from_bits(number()?), f32::from_bits(number()?));
        let spacing = f32::from_bits(number()?);
        if !corner.is_finite() || !spacing.is_finite() || spacing <= 0.0 {
            return Err("light probes nowhere".into());
        }
        let light = (0..probes).map(|_| Ok([number()?, number()?, number()?, number()?, number()?, number()?])).collect::<Result<Vec<_>, String>>()?;
        Some(ProbeGrid { count, corner, spacing, light })
    };
    // Where a light or object was and its shape (or a look: two numbers).
    let key = |number: &mut dyn FnMut() -> Result<u32, String>| -> Result<([u32; 12], u64), String> {
        let mut at = [0; 12];
        for bits in &mut at {
            *bits = number()?;
        }
        Ok((at, u64::from(number()?) | u64::from(number()?) << 32))
    };
    let (mut lights, mut lamps, mut others) = (Vec::new(), Vec::new(), Vec::new());
    if version >= 3 {
        let count = number()?;
        if count > MOST_LIGHTS {
            return Err(format!("{count} lights"));
        }
        for _ in 0..count {
            let (at, shape) = key(&mut number)?;
            lights.push(LightKey { at, shape });
        }
    }
    if version >= 4 {
        let count = number()?;
        if count > MOST_LIGHTS {
            return Err(format!("{count} lights"));
        }
        for _ in 0..count {
            let (at, shape) = key(&mut number)?;
            let look = u64::from(number()?) | u64::from(number()?) << 32;
            lamps.push((LightKey { at, shape }, look));
        }
        let count = number()?;
        if count > MOST_OTHERS {
            return Err(format!("{count} objects"));
        }
        for _ in 0..count {
            let (at, shape) = key(&mut number)?;
            others.push(SurfaceKey { at, shape });
        }
    }
    if at != bytes.len() {
        return Err("more after its end".into());
    }
    Ok((pages, placed, probes, lights, lamps, others))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::{lighting::LightingMethod, LightMobility};
    use avian3d::prelude::Collider;
    use bevy::render::mesh::VertexAttributeValues;

    #[test]
    fn a_levels_lightmaps_are_beside_it() {
        assert_eq!(lightmap_file(Path::new("assets/levels/Hall.level.ron")), PathBuf::from("assets/levels/Hall.lightmaps"));
        assert_eq!(lightmap_file(Path::new("x/Odd.ron")), PathBuf::from("x/Odd.ron.lightmaps"));
        assert_eq!(level_of_lightmap_file("Hall.lightmaps").as_deref(), Some("Hall.level.ron"));
        assert_eq!(level_of_lightmap_file("Hall.level.ron"), None);
        assert_eq!(level_of_lightmap_file(".lightmaps"), None);
    }

    fn some_lightmaps() -> (Vec<Page>, Vec<(SurfaceKey, Placed)>) {
        let pages = vec![Page { side: 16, texels: (0..256).collect() }];
        let key = SurfaceKey { at: [7; 12], shape: 0x1234_5678_9abc_def0 };
        let placed = Placed { page: 0, corner: UVec2::new(8, 0), resolution: 8, texels_per_metre: 12.5 };
        (pages, vec![(key, placed)])
    }

    #[test]
    fn lightmaps_are_read_back_as_written_and_a_bad_file_is_refused() {
        let (pages, placed) = some_lightmaps();
        let written = |probes: Option<&ProbeGrid>, lights: &[LightKey]| {
            to_bytes(&pages.iter().collect::<Vec<_>>(), &placed.iter().map(|(k, p)| (k, p)).collect::<Vec<_>>(), probes, Baked { lights, lamps: &[], others: &[] })
        };
        let bytes = written(None, &[]);
        assert_eq!(from_bytes(&bytes), Ok((pages.clone(), placed.clone(), None, Vec::new(), Vec::new(), Vec::new())));
        assert!(from_bytes(&bytes[..bytes.len() - 1]).is_err(), "cut short");
        assert!(from_bytes(b"NOSLMAPX").is_err());
        let mut off = bytes.clone();
        // Past its lights, lamps and others (none), its probes (none) and three numbers.
        let corner = off.len() - 12 - 16 - 4 - 8;
        off[corner..corner + 4].copy_from_slice(&12u32.to_le_bytes());
        assert_eq!(from_bytes(&off), Err("an object's lightmap off its page".into()));
        let mut later = bytes.clone();
        later[8] = 9;
        assert!(from_bytes(&later).unwrap_err().contains("another version"));
        let mut longer = bytes;
        longer.push(0);
        assert!(from_bytes(&longer).is_err(), "more than it says");

        // With light probes.
        let grid = ProbeGrid { count: UVec3::new(2, 1, 3), corner: Vec3::new(-1.0, 0.5, 2.0), spacing: 0.75, light: (0..6).map(|i| [i; 6]).collect() };
        let bytes = written(Some(&grid), &[]);
        assert_eq!(from_bytes(&bytes), Ok((pages.clone(), placed.clone(), Some(grid.clone()), Vec::new(), Vec::new(), Vec::new())));
        let mut many = bytes.clone();
        let count = bytes.len() - 6 * 6 * 4 - 7 * 4 - 4 - 8;
        many[count..count + 4].copy_from_slice(&100_000u32.to_le_bytes());
        assert!(from_bytes(&many).unwrap_err().contains("light probes"));

        // With the Baked lights whose own light the probes hold.
        let lights = [LightKey { at: [3; 12], shape: 0xfeed_beef_0000_0001 }, LightKey { at: [4; 12], shape: 2 }];
        let bytes = written(Some(&grid), &lights);
        assert_eq!(from_bytes(&bytes), Ok((pages.clone(), placed.clone(), Some(grid.clone()), lights.to_vec(), Vec::new(), Vec::new())));
        let mut too_many = bytes.clone();
        let count = bytes.len() - 2 * 14 * 4 - 4 - 8;
        too_many[count..count + 4].copy_from_slice(&(MOST_LIGHTS + 1).to_le_bytes());
        assert!(from_bytes(&too_many).unwrap_err().contains("lights"));

        // With every light baked and how it looked, and the objects baked with no lightmap.
        let lamps = [(lights[0], 0x1234_0000_5678u64), (LightKey { at: [9; 12], shape: 5 }, u64::MAX)];
        let others = [SurfaceKey { at: [1; 12], shape: 77 }];
        let full = to_bytes(&pages.iter().collect::<Vec<_>>(), &placed.iter().map(|(k, p)| (k, p)).collect::<Vec<_>>(), Some(&grid), Baked { lights: &lights, lamps: &lamps, others: &others });
        assert_eq!(from_bytes(&full), Ok((pages.clone(), placed.clone(), Some(grid.clone()), lights.to_vec(), lamps.to_vec(), others.to_vec())));
        let mut many_others = full.clone();
        let count = full.len() - 14 * 4 - 4;
        many_others[count..count + 4].copy_from_slice(&(MOST_OTHERS + 1).to_le_bytes());
        assert!(from_bytes(&many_others).unwrap_err().contains("objects"));

        // A file of version 3 (part 2b's): read, naming no lamps or others.
        let mut three = written(Some(&grid), &lights);
        three.truncate(three.len() - 8);
        three[8..12].copy_from_slice(&3u32.to_le_bytes());
        assert_eq!(from_bytes(&three), Ok((pages.clone(), placed.clone(), Some(grid.clone()), lights.to_vec(), Vec::new(), Vec::new())));
        // A file of version 2 (part 2a's, its probes with bounced light only): read,
        // naming no lights, so all of them stay live.
        let mut older = written(Some(&grid), &[]);
        older.truncate(older.len() - 12);
        older[8..12].copy_from_slice(&2u32.to_le_bytes());
        assert_eq!(from_bytes(&older), Ok((pages, placed, Some(grid), Vec::new(), Vec::new(), Vec::new())));
    }

    #[test]
    fn light_probes_are_laid_out_as_bevys_irradiance_volumes_read_them() {
        // Two probes along x, one along y and z: each way it faces its own number.
        let light = vec![[1, 2, 3, 4, 5, 6], [11, 12, 13, 14, 15, 16]];
        let image = probe_image(&ProbeGrid { count: UVec3::new(2, 1, 1), corner: Vec3::ZERO, spacing: 1.0, light });
        assert_eq!(image.texture_descriptor.size, Extent3d { width: 2, height: 2, depth_or_array_layers: 3 });
        assert_eq!(image.texture_descriptor.dimension, TextureDimension::D3);
        let texels: Vec<u32> = image.data.as_ref().unwrap().chunks_exact(4).map(|b| u32::from_le_bytes(b.try_into().unwrap())).collect();
        // Slice by slice (x, then y, then z): facing +X and -X (in the second
        // half), then +Y and -Y, then +Z and -Z.
        assert_eq!(texels, [1, 11, 2, 12, 3, 13, 4, 14, 5, 15, 6, 16]);
    }

    /// The lightmaps on their own, baked as a game does (in the frame), in a level
    /// saved to `file` (none: not saved).
    fn lightmap_app(method: LightingMethod, file: Option<PathBuf>) -> App {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default()))
            .init_asset::<Mesh>()
            .init_asset::<NosMaterial>()
            .init_asset::<Image>()
            .insert_resource(ActiveLightingMethod(method))
            .insert_resource(CurrentLevel { path: file, generation: 1, ..default() })
            .add_plugins(LightmapPlugin);
        app
    }

    /// A floor 4 m across lit by a Baked light, and a box on it.
    fn lit_floor(app: &mut App) -> (Entity, Entity) {
        let world = app.world_mut();
        let floor = world.resource_mut::<Assets<Mesh>>().add(Plane3d::default().mesh().size(4.0, 4.0));
        let floor = world.spawn((StaticGeometry, Mesh3d(floor), GlobalTransform::IDENTITY)).id();
        let mut own = Cuboid::from_size(Vec3::splat(0.5)).mesh().build();
        own.insert_attribute(Mesh::ATTRIBUTE_UV_1, unwrap::tests::good_own_uvs(&own));
        let cube = world.resource_mut::<Assets<Mesh>>().add(own);
        let cube = world.spawn((StaticGeometry, Mesh3d(cube), GlobalTransform::from_xyz(0.0, 0.25, 0.0))).id();
        world.spawn((NosPointLight { mode: LightMobility::Baked, ..default() }, GlobalTransform::from_xyz(0.0, 2.0, 1.0)));
        (floor, cube)
    }

    #[test]
    fn pages_are_the_layers_of_one_texture_a_smaller_in_its_corner() {
        let pages = [Page { side: 4, texels: (0..16).collect() }, Page { side: 2, texels: vec![7, 8, 9, 10] }];
        let image = image_of(&pages, 4);
        assert_eq!(image.texture_descriptor.size, Extent3d { width: 4, height: 4, depth_or_array_layers: 2 });
        let texels: Vec<u32> = image.data.as_ref().unwrap().chunks_exact(4).map(|b| u32::from_le_bytes(b.try_into().unwrap())).collect();
        assert_eq!(texels[..16], (0..16).collect::<Vec<_>>()[..]);
        assert_eq!(texels[16..24], [7, 8, 0, 0, 9, 10, 0, 0]);
        assert!(texels[24..].iter().all(|t| *t == 0));
    }

    /// The page an object shows its lightmap from, and where on it (its second UVs' bounds).
    fn shows(app: &App, entity: Entity) -> Option<(u8, Rect)> {
        let on = app.world().get::<OnLightmap>(entity)?;
        let mesh = app.world().resource::<Assets<Mesh>>().get(&app.world().get::<Mesh3d>(entity)?.0)?;
        let Some(VertexAttributeValues::Float32x2(uvs)) = mesh.attribute(Mesh::ATTRIBUTE_UV_1) else { return None };
        let rect = uvs.iter().fold(Rect { min: Vec2::MAX, max: Vec2::MIN }, |rect, uv| rect.union_point(Vec2::from(*uv)));
        Some((on.0, rect))
    }

    /// Where the shown light probes are, and whether they light lightmapped things;
    /// `None` without (more than one is wrong).
    fn probe_volume(app: &mut App) -> Option<(Transform, bool)> {
        let mut volumes = app.world_mut().query_filtered::<(&Transform, &IrradianceVolume), With<LightProbe>>();
        let all: Vec<_> = volumes.iter(app.world()).map(|(at, volume)| (*at, volume.affects_lightmapped_meshes)).collect();
        assert!(all.len() <= 1, "{all:?}");
        all.first().copied()
    }

    #[test]
    fn baked_lightmaps_are_shown_only_per_pixel_and_on_what_stayed_where_it_was() {
        let mut app = lightmap_app(LightingMethod::PerPixel, None);
        let (floor, cube) = lit_floor(&mut app);
        let material = app.world_mut().resource_mut::<Assets<NosMaterial>>().add(NosMaterial::default());
        let floor_mesh = app.world().get::<Mesh3d>(floor).unwrap().0.clone();
        let cube_mesh = app.world().get::<Mesh3d>(cube).unwrap().0.clone();
        app.update();
        app.world_mut().send_event(BakeLightmapsRequest);
        app.update();
        assert_eq!(app.world().resource::<LightmapReport>().objects, 2);
        assert_eq!(app.world().resource::<LevelLightmaps>().objects(), 2);
        app.update();
        // Each on a copy of its mesh, with its place on the page as second UVs (the
        // box's from its own).
        let ((floor_page, floor_rect), (cube_page, cube_rect)) = (shows(&app, floor).unwrap(), shows(&app, cube).unwrap());
        assert_eq!((floor_page, cube_page), (0, 0));
        assert!(floor_rect.min.cmpge(Vec2::ZERO).all() && floor_rect.max.cmple(Vec2::ONE).all());
        assert!(floor_rect.intersect(cube_rect).is_empty(), "{floor_rect:?} {cube_rect:?}");
        assert!(app.world().get::<Mesh3d>(floor).unwrap().0 != floor_mesh && app.world().get::<Mesh3d>(cube).unwrap().0 != cube_mesh);
        // Still a list of triangles, as the one it had (what its collision is
        // made from as play starts).
        let meshes = app.world().resource::<Assets<Mesh>>();
        let shown = meshes.get(&app.world().get::<Mesh3d>(floor).unwrap().0).unwrap();
        let had = meshes.get(&floor_mesh).unwrap();
        assert_eq!(shown.indices().map(|i| i.len()), had.indices().map(|i| i.len()));
        assert!(Collider::trimesh_from_mesh(shown).is_some());
        // Every material has the lightmaps: a page in each layer of one texture.
        let texture = app.world().resource::<Assets<NosMaterial>>().get(&material).unwrap().lightmaps.clone().unwrap();
        let image = app.world().resource::<Assets<Image>>().get(&texture).unwrap();
        assert_eq!(image.texture_view_descriptor.as_ref().and_then(|d| d.dimension), Some(TextureViewDimension::D2Array));
        assert_eq!(image.texture_descriptor.size.depth_or_array_layers, 1);
        // The light probes over them, as one of Bevy's irradiance volumes.
        let volume = probe_volume(&mut app).expect("shown");
        assert!(volume.0.scale.cmpge(Vec3::new(4.0, 0.5, 4.0)).all() && volume.0.translation.distance(Vec3::new(0.0, 0.25, 0.0)) < 0.6, "{:?}", volume.0);
        assert!(!volume.1);
        assert!(app.world().resource::<LevelLightmaps>().light_probes() > 0);
        // Its mesh set once as it got its lightmap, not again each frame.
        let changed = |app: &App| app.world().entity(cube).get_ref::<Mesh3d>().unwrap().last_changed();
        let settled = changed(&app);
        app.update();
        app.update();
        assert_eq!(changed(&app), settled);

        // Lit per vertex: nothing of it.
        app.world_mut().resource_mut::<ActiveLightingMethod>().0 = LightingMethod::PerVertex;
        app.update();
        assert_eq!((shows(&app, floor), shows(&app, cube)), (None, None));
        assert_eq!(app.world().get::<Mesh3d>(floor).unwrap().0, floor_mesh, "the mesh it had");
        assert_eq!(app.world().resource::<Assets<NosMaterial>>().get(&material).unwrap().lightmaps, None);
        assert!(probe_volume(&mut app).is_none());
        app.world_mut().resource_mut::<ActiveLightingMethod>().0 = LightingMethod::PerPixel;
        app.update();
        assert_eq!(shows(&app, floor), Some((0, floor_rect)));
        assert!(probe_volume(&mut app).is_some());

        // Moved: it's no longer what was baked.
        app.world_mut().entity_mut(cube).insert(GlobalTransform::from_xyz(1.0, 0.25, 0.0));
        app.update();
        assert_eq!(shows(&app, cube), None);
        assert_eq!(app.world().get::<Mesh3d>(cube).unwrap().0, cube_mesh);
        assert!(app.world().get::<Lightmapped>(cube).is_none());
        app.world_mut().entity_mut(floor).remove::<StaticGeometry>();
        app.update();
        assert_eq!(shows(&app, floor), None, "made movable");
        assert_eq!(app.world().get::<Mesh3d>(floor).unwrap().0, floor_mesh);
    }

    #[test]
    fn a_turn_typed_in_and_read_back_from_the_level_keeps_its_lightmap() {
        use crate::level::TransformData;
        // A turn as Properties makes it, and as the level gives it back: the
        // same to a hair, not to the bit.
        let (typed, read) = (0..200)
            .map(|i| {
                let typed = Transform::from_xyz(0.5, 0.25, -0.3).with_rotation(Quat::from_euler(EulerRot::YXZ, 0.1 * i as f32, 0.37, 0.05));
                (typed, Transform::from(&TransformData::from(&typed)))
            })
            .find(|(typed, read)| typed.rotation.to_array() != read.rotation.to_array())
            .expect("one that normalize() changes");
        let bits = |at: Transform| crate::bake::bits_of(&GlobalTransform::from(at).affine());
        assert_ne!(bits(typed), bits(read), "not the same to the bit");
        let dir = std::env::temp_dir().join(format!("nos-lightmaps-turned-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let level = dir.join("Turned.level.ron");
        let place = |app: &mut App, at: Transform| {
            let floor = app.world_mut().resource_mut::<Assets<Mesh>>().add(Cuboid::from_size(Vec3::new(2.0, 0.1, 1.0)));
            let object = app.world_mut().spawn((StaticGeometry, Mesh3d(floor), GlobalTransform::from(at))).id();
            app.world_mut().spawn((NosPointLight { mode: LightMobility::Baked, ..default() }, GlobalTransform::from_xyz(0.0, 2.0, 0.0)));
            object
        };
        let mut app = lightmap_app(LightingMethod::PerPixel, Some(level.clone()));
        place(&mut app, typed);
        app.world_mut().send_event(BakeLightmapsRequest);
        app.update();
        assert!(lightmap_file(&level).exists());

        let mut again = lightmap_app(LightingMethod::PerPixel, Some(level));
        let object = place(&mut again, read);
        again.update();
        again.update();
        assert!(shows(&again, object).is_some(), "still its lightmap");
        // Moved a little more than a hair: not its any longer.
        again.world_mut().entity_mut(object).insert(GlobalTransform::from(read.with_translation(read.translation + Vec3::X * 0.01)));
        again.update();
        assert!(shows(&again, object).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn they_are_read_only_once_lit_per_pixel() {
        let dir = std::env::temp_dir().join(format!("nos-lightmaps-later-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let level = dir.join("Later.level.ron");
        let mut app = lightmap_app(LightingMethod::PerPixel, Some(level.clone()));
        lit_floor(&mut app);
        app.world_mut().send_event(BakeLightmapsRequest);
        app.update();
        let mut later = lightmap_app(LightingMethod::PerVertex, Some(level.clone()));
        let (floor, _) = lit_floor(&mut later);
        later.update();
        let lightmaps = later.world().resource::<LevelLightmaps>();
        assert_eq!((lightmaps.objects(), lightmaps.file()), (0, Some(lightmap_file(&level).as_path())), "known, not read");
        assert!(lightmaps.texture.is_none());
        later.world_mut().resource_mut::<ActiveLightingMethod>().0 = LightingMethod::PerPixel;
        later.update();
        later.update();
        assert_eq!(later.world().resource::<LevelLightmaps>().objects(), 2);
        assert!(shows(&later, floor).is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_new_bake_is_shown_at_once() {
        let mut app = lightmap_app(LightingMethod::PerPixel, None);
        let (floor, _) = lit_floor(&mut app);
        app.world_mut().send_event(BakeLightmapsRequest);
        app.update();
        app.update();
        let first = app.world().get::<Mesh3d>(floor).unwrap().0.clone();
        let texture = app.world().resource::<LevelLightmaps>().texture.clone();
        assert!(shows(&app, floor).is_some());
        app.world_mut().send_event(BakeLightmapsRequest);
        app.update();
        app.update();
        assert!(shows(&app, floor).is_some());
        assert_ne!(app.world().get::<Mesh3d>(floor).unwrap().0, first, "a copy for the new");
        assert_ne!(app.world().resource::<LevelLightmaps>().texture, texture);
        // Gone with the object: nothing is kept for it.
        app.world_mut().despawn(floor);
        app.update();
    }

    #[test]
    fn lightmaps_are_written_beside_the_level_and_read_as_it_opens() {
        let dir = std::env::temp_dir().join(format!("nos-lightmaps-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let level = dir.join("Hall.level.ron");
        let file = lightmap_file(&level);
        let _ = std::fs::remove_file(&file);

        // Not saved yet: kept until it is.
        let mut app = lightmap_app(LightingMethod::PerPixel, None);
        let (floor, _) = lit_floor(&mut app);
        app.world_mut().send_event(BakeLightmapsRequest);
        app.update();
        assert!(app.world().resource::<LevelLightmaps>().file().is_none());
        {
            let mut current = app.world_mut().resource_mut::<CurrentLevel>();
            (current.path, current.saves) = (Some(level.clone()), 1);
        }
        app.update();
        assert_eq!(app.world().resource::<LevelLightmaps>().file(), Some(file.as_path()));
        let written = std::fs::read(&file).unwrap();

        // Baked with a file: written at once.
        app.world_mut().send_event(BakeLightmapsRequest);
        app.update();
        assert_eq!(std::fs::read(&file).unwrap(), written, "the same light, the same file");
        app.update();

        // Opened again (a game, or the editor later): read, and shown.
        let mut again = lightmap_app(LightingMethod::PerPixel, Some(level.clone()));
        let (floor_again, _) = lit_floor(&mut again);
        again.update();
        again.update();
        assert_eq!(again.world().resource::<LevelLightmaps>().objects(), 2);
        let rect = |app: &App, e: Entity| shows(app, e);
        assert!(rect(&again, floor_again).is_some());
        assert_eq!(rect(&again, floor_again), rect(&app, floor));
        // Another level opens: they go.
        again.world_mut().resource_mut::<CurrentLevel>().generation += 1;
        again.world_mut().resource_mut::<CurrentLevel>().path = None;
        again.update();
        again.update();
        assert_eq!(again.world().resource::<LevelLightmaps>().objects(), 0);
        assert!(rect(&again, floor_again).is_none());
        // A broken file: none, and the level still opens.
        std::fs::write(&file, b"NOSLMAPS").unwrap();
        let mut broken = lightmap_app(LightingMethod::PerPixel, Some(level));
        broken.update();
        assert_eq!(broken.world().resource::<LevelLightmaps>().objects(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Whether `light` is taken as all baked ([`InLightmaps`]).
    fn all_baked(app: &App, light: Entity) -> bool {
        app.world().get::<InLightmaps>(light).is_some()
    }

    /// A light at `at` above the lit floor.
    fn lamp(app: &mut App, light: NosPointLight, at: Vec3) -> Entity {
        app.world_mut().spawn((light, GlobalTransform::from_translation(at))).id()
    }

    #[test]
    fn baked_lights_named_by_the_lightmaps_have_no_real_time_light_and_others_stay_live() {
        let dir = std::env::temp_dir().join(format!("nos-lightmaps-lights-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let level = dir.join("Lights.level.ron");
        let mut app = lightmap_app(LightingMethod::PerPixel, Some(level.clone()));
        app.add_plugins(bevy::state::app::StatesPlugin).insert_state(EngineMode::Editing);
        lit_floor(&mut app);
        let baked = NosPointLight { mode: LightMobility::Baked, ..default() };
        let spot = lamp(&mut app, NosPointLight { angle: Some(40.0), ..baked.clone() }, Vec3::new(1.0, 2.0, 0.0));
        let both = lamp(&mut app, NosPointLight { mode: LightMobility::Both, ..default() }, Vec3::new(-1.0, 2.0, 0.0));
        let grouped = lamp(&mut app, NosPointLight { groups: crate::render::LightGroups::new(false, true, false), ..baked.clone() }, Vec3::new(0.0, 2.0, -1.0));
        let dynamic = lamp(&mut app, NosPointLight::default(), Vec3::new(0.0, 2.0, 1.5));
        app.update();
        assert!(!all_baked(&app, spot), "no bake yet: live");
        app.world_mut().send_event(BakeLightmapsRequest);
        app.update();
        app.update();
        // The spot and the lit floor's own lamp: their light in the probes.
        assert_eq!(app.world().resource::<LevelLightmaps>().baked_lights(), 2);
        assert!(all_baked(&app, spot));
        assert!(!all_baked(&app, both) && !all_baked(&app, grouped) && !all_baked(&app, dynamic), "Both, groups of its own, Dynamic: live");
        // Added after the bake, even just where one was baked as another shape: live.
        let added = lamp(&mut app, NosPointLight { angle: Some(20.0), ..baked.clone() }, Vec3::new(1.0, 2.0, 0.0));
        app.update();
        assert!(!all_baked(&app, added));

        // In the editor: moved, it's lit live again; back where it was, baked.
        app.world_mut().entity_mut(spot).insert(GlobalTransform::from_xyz(1.0, 2.5, 0.0));
        app.update();
        assert!(!all_baked(&app, spot), "moved since");
        app.world_mut().entity_mut(spot).insert(GlobalTransform::from_xyz(1.0, 2.0 + 1e-6, 0.0));
        app.update();
        assert!(all_baked(&app, spot), "within a hair of where it was");
        // Made Dynamic it's live; lit per vertex none is marked.
        app.world_mut().get_mut::<NosPointLight>(spot).unwrap().mode = LightMobility::Dynamic;
        app.update();
        assert!(!all_baked(&app, spot));
        app.world_mut().get_mut::<NosPointLight>(spot).unwrap().mode = LightMobility::Baked;
        app.update();
        assert!(all_baked(&app, spot));
        app.world_mut().resource_mut::<ActiveLightingMethod>().0 = LightingMethod::PerVertex;
        app.update();
        assert!(!all_baked(&app, spot), "per vertex: nothing of it");
        app.world_mut().resource_mut::<ActiveLightingMethod>().0 = LightingMethod::PerPixel;
        app.update();
        assert!(all_baked(&app, spot));

        // Playing: game code moving it or making it brighter leaves its light as
        // baked (as lit per vertex), making it Dynamic doesn't.
        app.world_mut().resource_mut::<NextState<EngineMode>>().set(EngineMode::Playing);
        app.update();
        app.world_mut().entity_mut(spot).insert(GlobalTransform::from_xyz(3.0, 2.0, 0.0));
        app.world_mut().get_mut::<NosPointLight>(spot).unwrap().intensity = 9.0;
        app.update();
        assert!(all_baked(&app, spot), "as baked while playing");
        let made_live = lamp(&mut app, baked.clone(), Vec3::new(5.0, 2.0, 0.0));
        app.update();
        assert!(!all_baked(&app, made_live), "one made while playing isn't baked");
        // Stopped, put back as it was: nothing left of it.
        app.world_mut().resource_mut::<NextState<EngineMode>>().set(EngineMode::Editing);
        app.world_mut().despawn(made_live);
        app.update();
        assert!(!all_baked(&app, spot), "where game code left it, not baked");
        app.world_mut().entity_mut(spot).insert(GlobalTransform::from_xyz(1.0, 2.0, 0.0));
        app.world_mut().get_mut::<NosPointLight>(spot).unwrap().intensity = baked.intensity;
        app.update();
        assert!(all_baked(&app, spot), "put back at Stop: baked again");

        // Read with the level: the same lights baked.
        let mut again = lightmap_app(LightingMethod::PerPixel, Some(level));
        lit_floor(&mut again);
        let spot_again = lamp(&mut again, NosPointLight { angle: Some(40.0), ..baked.clone() }, Vec3::new(1.0, 2.0, 0.0));
        let both_again = lamp(&mut again, NosPointLight { mode: LightMobility::Both, ..default() }, Vec3::new(-1.0, 2.0, 0.0));
        again.update();
        again.update();
        assert!(all_baked(&again, spot_again) && !all_baked(&again, both_again));
        // Another level: no lightmaps, all live.
        {
            let mut current = again.world_mut().resource_mut::<CurrentLevel>();
            (current.generation, current.path) = (current.generation + 1, None);
        }
        again.update();
        assert!(!all_baked(&again, spot_again));
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn unbaked(app: &App) -> (usize, usize) {
        let unbaked = app.world().resource::<UnbakedLighting>();
        (unbaked.parts, unbaked.lights)
    }

    #[test]
    fn what_changed_since_the_bake_is_counted() {
        let mut app = lightmap_app(LightingMethod::PerPixel, None);
        let (floor, cube) = lit_floor(&mut app);
        app.update();
        assert_eq!(unbaked(&app), (2, 1), "nothing baked yet, with a Baked light to bake");
        app.world_mut().send_event(BakeLightmapsRequest);
        app.update();
        app.update();
        assert_eq!(unbaked(&app), (0, 0), "as baked");
        assert!(!app.world().resource::<UnbakedLighting>().needs_baking());

        // An object moved, and back: counted, then not.
        app.world_mut().entity_mut(cube).insert(GlobalTransform::from_xyz(1.0, 0.25, 0.0));
        app.update();
        assert_eq!(unbaked(&app), (1, 0));
        app.world_mut().entity_mut(cube).insert(GlobalTransform::from_xyz(0.0, 0.25, 0.0));
        app.update();
        app.update();
        assert_eq!(unbaked(&app), (0, 0));
        // Added, made movable, gone: each counts.
        let mesh = app.world_mut().resource_mut::<Assets<Mesh>>().add(Cuboid::from_size(Vec3::splat(0.2)));
        let added = app.world_mut().spawn((StaticGeometry, Mesh3d(mesh), GlobalTransform::from_xyz(-1.0, 0.1, 0.0))).id();
        app.update();
        assert_eq!(unbaked(&app), (1, 0), "added");
        app.world_mut().despawn(added);
        app.world_mut().entity_mut(floor).remove::<StaticGeometry>();
        app.update();
        assert_eq!(unbaked(&app), (1, 0), "the floor baked, now movable");
        app.world_mut().entity_mut(floor).insert(StaticGeometry);
        app.update();
        app.update();
        assert_eq!(unbaked(&app), (0, 0));

        // A Baked light's colour, brightness or reach changed; moved; one added; one gone.
        let light = {
            let mut lights = app.world_mut().query_filtered::<Entity, With<NosPointLight>>();
            lights.single(app.world()).unwrap()
        };
        let changes: [&dyn Fn(&mut NosPointLight); 3] = [&|l| l.intensity = 3.0, &|l| l.color = Color::srgb(1.0, 0.2, 0.2), &|l| l.range = 2.0];
        for change in changes {
            let before = app.world().get::<NosPointLight>(light).unwrap().clone();
            change(&mut app.world_mut().get_mut::<NosPointLight>(light).unwrap());
            app.update();
            assert_eq!(unbaked(&app), (0, 1));
            *app.world_mut().get_mut::<NosPointLight>(light).unwrap() = before;
            app.update();
            assert_eq!(unbaked(&app), (0, 0));
        }
        app.world_mut().entity_mut(light).insert(GlobalTransform::from_xyz(0.0, 2.5, 1.0));
        app.update();
        assert_eq!(unbaked(&app), (0, 1), "moved");
        app.world_mut().entity_mut(light).insert(GlobalTransform::from_xyz(0.0, 2.0, 1.0));
        let dynamic = lamp(&mut app, NosPointLight::default(), Vec3::Y);
        app.update();
        assert_eq!(unbaked(&app), (0, 0), "a Dynamic light isn't baked");
        app.world_mut().get_mut::<NosPointLight>(dynamic).unwrap().mode = LightMobility::Both;
        app.update();
        assert_eq!(unbaked(&app), (0, 1), "a Both one is");
        app.world_mut().despawn(dynamic);
        app.world_mut().despawn(light);
        app.update();
        assert_eq!(unbaked(&app), (0, 1), "the baked one gone");

        // Lit per vertex, nothing to say.
        app.world_mut().resource_mut::<ActiveLightingMethod>().0 = LightingMethod::PerVertex;
        app.update();
        assert_eq!(unbaked(&app), (0, 0));
    }

    #[test]
    fn a_flickering_light_is_baked_at_its_steady_brightness_and_stays_as_baked() {
        let mut app = lightmap_app(LightingMethod::PerPixel, None);
        app.add_plugins(crate::demo::DemoPlugin);
        lit_floor(&mut app);
        let light = {
            let mut lights = app.world_mut().query_filtered::<Entity, With<NosPointLight>>();
            lights.single(app.world()).unwrap()
        };
        app.world_mut().entity_mut(light).insert(DemoFlicker { base_intensity: 1.0 });
        app.update();
        app.world_mut().send_event(BakeLightmapsRequest);
        app.update();
        app.update();
        for frame in 0..10 {
            std::thread::sleep(std::time::Duration::from_millis(5));
            app.update();
            assert_eq!(unbaked(&app), (0, 0), "frame {frame}: {}", app.world().get::<NosPointLight>(light).unwrap().intensity);
        }
        assert_ne!(app.world().get::<NosPointLight>(light).unwrap().intensity, 1.0, "it flickers");
        // Its steady brightness changed: no longer as baked.
        app.world_mut().get_mut::<DemoFlicker>(light).unwrap().base_intensity = 2.0;
        app.update();
        assert_eq!(unbaked(&app), (0, 1));
    }

    #[test]
    fn a_level_with_nothing_to_bake_needs_no_baking() {
        let mut app = lightmap_app(LightingMethod::PerPixel, None);
        let mesh = app.world_mut().resource_mut::<Assets<Mesh>>().add(Cuboid::from_size(Vec3::ONE));
        app.world_mut().spawn((StaticGeometry, Mesh3d(mesh), GlobalTransform::IDENTITY));
        app.world_mut().spawn((NosPointLight::default(), GlobalTransform::from_xyz(0.0, 2.0, 0.0)));
        app.update();
        assert_eq!(unbaked(&app), (0, 0), "no lightmaps and no lights to bake");
        // While playing, nothing is counted.
        app.add_plugins(bevy::state::app::StatesPlugin).insert_state(EngineMode::Playing);
        app.world_mut().spawn((NosPointLight { mode: LightMobility::Baked, ..default() }, GlobalTransform::IDENTITY));
        app.update();
        assert_eq!(unbaked(&app), (0, 0));
    }

    #[test]
    fn an_objects_own_resolution_and_the_levels_bake_bounds_are_baked_with() {
        let mut app = lightmap_app(LightingMethod::PerPixel, None);
        let (floor, cube) = lit_floor(&mut app);
        // The floor's part of an object of its own resolution, as a model's parts are.
        let object = app.world_mut().spawn(LightmapResolution(32.0)).id();
        app.world_mut().entity_mut(floor).insert(ChildOf(object));
        // Bake Bounds round the box only.
        let bounds = ObjectKind::BakeBounds(BakeBounds { size: [1.0, 1.0, 1.0] });
        app.world_mut().spawn((LevelObject(bounds), GlobalTransform::from_xyz(0.0, 0.25, 0.0)));
        app.update();
        app.world_mut().send_event(BakeLightmapsRequest);
        app.update();
        let lightmaps = app.world().resource::<LevelLightmaps>();
        let per_metre: Vec<f32> = {
            let mut placed: Vec<&Placed> = lightmaps.placed.values().collect();
            placed.sort_by(|a, b| a.texels_per_metre.total_cmp(&b.texels_per_metre));
            placed.iter().map(|p| p.texels_per_metre).collect()
        };
        assert_eq!(per_metre, [0.0, 32.0], "the box's own UVs, the floor at its object's");
        let grid = lightmaps.probes.as_ref().unwrap();
        assert!(grid.size().x <= 2.0 && grid.size().z <= 2.0, "kept to the bounds: {}", grid.size());
        let _ = cube;

        // The project's texels a metre, for what has none of its own.
        app.insert_resource(ProjectSettings::default());
        app.world_mut().resource_mut::<ProjectSettings>().rendering.lightmap_texels_per_metre = 4.0;
        app.update();
        assert_eq!(app.world().resource::<BakeSettings>().lightmap_texels_per_metre, 4.0);
        app.world_mut().resource_mut::<ProjectSettings>().rendering.lightmap_texels_per_metre = 9999.0;
        app.update();
        assert_eq!(app.world().resource::<BakeSettings>().lightmap_texels_per_metre, LIGHTMAP_TEXELS.1, "kept to the most");
    }

    #[test]
    fn a_bake_bounds_and_an_objects_resolution_are_kept_in_the_level() {
        use crate::level::{object_data, spawn_object, LevelObjectData};
        let mut app = lightmap_app(LightingMethod::PerPixel, None);
        let mut data = LevelObjectData::new("Bounds", Transform::from_xyz(1.0, 2.0, 3.0), ObjectKind::BakeBounds(BakeBounds { size: [4.0, 5.0, 6.0] }));
        data.lightmap_resolution = Some(1000.0);
        let id = spawn_object(app.world_mut(), &data);
        assert_eq!(app.world().get::<LightmapResolution>(id), Some(&LightmapResolution(LIGHTMAP_TEXELS.1)), "kept to the most");
        let back = object_data(app.world().entity(id)).unwrap();
        assert_eq!(back.kind, data.kind);
        assert_eq!(back.lightmap_resolution, Some(LIGHTMAP_TEXELS.1));
        let text = ron::to_string(&back).unwrap();
        assert!(text.contains("BakeBounds((size:(4.0,5.0,6.0)))"), "{text}");
        data.lightmap_resolution = None;
        assert!(crate::level::apply_object(app.world_mut(), id, &data));
        assert!(app.world().get::<LightmapResolution>(id).is_none());
    }

    #[test]
    fn a_bake_in_the_background_reports_how_far_it_is_and_lands_once() {
        let mut app = lightmap_app(LightingMethod::PerPixel, None);
        app.insert_resource(BakeSettings { in_background: true, ..default() });
        lit_floor(&mut app);
        app.world_mut().send_event(BakeLightmapsRequest);
        app.update();
        assert!(app.world().resource::<LightmapBuild>().is_running());
        let start = Instant::now();
        while app.world().resource::<LightmapBuild>().is_running() {
            assert!(start.elapsed() < Duration::from_secs(60));
            let progress = app.world().resource::<LightmapBuild>().progress().unwrap();
            assert!((0.0..=1.0).contains(&progress));
            std::thread::sleep(Duration::from_millis(2));
            app.update();
        }
        assert_eq!(app.world().resource::<LevelLightmaps>().objects(), 2);
        // A bake for a level that's gone never lands.
        app.world_mut().send_event(BakeLightmapsRequest);
        app.update();
        app.world_mut().resource_mut::<CurrentLevel>().generation += 1;
        app.update();
        assert!(!app.world().resource::<LightmapBuild>().is_running());
        assert_eq!(app.world().resource::<LevelLightmaps>().objects(), 0);
    }
}
