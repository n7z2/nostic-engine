//! **Leaves, grass and other thin things** from Blender: cut-out pictures on flat
//! faces, which the engine would light, draw and shrink as it does a wall.
//! Unreal: foliage's materials (Two Sided, normals bent to the ground's or the
//! crown's) and a texture's Scale Mips for Alpha Coverage.
//!
//! What's set is the object's ([`Leaves`], in [`crate::look::Look`]), or that of
//! copies of one mesh ([`crate::copies::CopySettings`]); nothing is changed
//! unless it is.
//!
//! * **Lit as** ([`LitAs`]). A leaf turned from the light is dark, so a crown is
//!   spotted and grass darker than its ground. What an artist would do about it in
//!   Blender (custom normals) is done to a copy of the mesh ([`with_normals`]): so it's
//!   right wherever normals are read, baked light and both lighting methods.
//! * **Both sides.** The back of a face isn't drawn, unless it's asked for. Not
//!   read from the model's file: Blender writes `doubleSided` for every material
//!   whose Backface Culling is off, as it is unless someone thought of it.
//! * **Full far away.** A texture's smaller copies are averages, where a thin blade
//!   is soon less than half there and so cut out: far grass goes bald. The texture
//!   gets smaller copies as full as itself ([`full_picture`]), a set of its own: other
//!   things with the same file keep theirs.

use bevy::{
    image::{ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor},
    platform::collections::{HashMap, HashSet},
    prelude::*,
    render::{
        mesh::VertexAttributeValues,
        render_resource::{Face, TextureDimension, TextureFormat, TextureUsages},
    },
    math::{Affine3A, Vec3A},
    tasks::{ComputeTaskPool, TaskPool},
};
use serde::{Deserialize, Serialize};

use super::{mipmap::{self, PreparedTextures}, texture_layers::pixels, NosMaterial, NosRenderSettings};

/// A part whose normals point out of its object's crown, worked out as it's drawn
/// ([`SurfaceLeaves::crown`]).
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct InCrown {
    pub object: Entity,
    /// From the object's own space to its crown's ([`crown_of`]).
    pub to_crown: Affine3A,
}

/// Gives materials of parts [`InCrown`] where their object's crown is, from the
/// world: when they're placed, moved or set otherwise.
#[allow(clippy::type_complexity)]
pub(crate) fn hold_crowns(
    parts: Query<(Entity, &InCrown, &MeshMaterial3d<NosMaterial>)>,
    changed: Query<(), Or<(Changed<InCrown>, Changed<MeshMaterial3d<NosMaterial>>)>>,
    moved: Query<(), Changed<GlobalTransform>>,
    places: Query<&GlobalTransform>,
    mut materials: ResMut<Assets<NosMaterial>>,
    mut seen: Local<Vec<AssetId<NosMaterial>>>,
) {
    seen.clear();
    for (part, crown, material) in &parts {
        if seen.contains(&material.0.id()) || !(moved.contains(crown.object) || changed.contains(part)) {
            continue;
        }
        seen.push(material.0.id());
        let Ok(object) = places.get(crown.object) else { continue };
        let now = crown.to_crown * object.affine().inverse();
        // Looked at first: `get_mut` alone marks the material changed.
        if materials.get(&material.0).is_some_and(|material| material.crown != now) {
            if let Some(material) = materials.get_mut(&material.0) {
                material.crown = now;
            }
        }
    }
}

/// How the leaves, grass or other thin parts of an object are shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Leaves {
    /// Which light falls on them. Of an object with cut-out parts only those follow
    /// it: a tree's trunk and the ground grass stands on are lit as they are (and
    /// see-through parts: leaves are cut out).
    #[serde(skip_serializing_if = "is_own")]
    pub lit_as: LitAs,
    /// The backs of faces are drawn too. Unreal: Two Sided.
    #[serde(skip_serializing_if = "is_off")]
    pub both_sides: bool,
    /// Cut-out parts stay as full far away as they are close by. Unreal: a
    /// texture's Scale Mips for Alpha Coverage.
    #[serde(skip_serializing_if = "is_off")]
    pub full_far_away: bool,
}

/// What something is lit as ([`Leaves::lit_as`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum LitAs {
    /// By the way its faces (or its normals from Blender) look.
    #[default]
    Itself,
    /// As the ground below it, whichever way its faces look: grass, low plants.
    Ground,
    /// As a round thing about as big as itself: a tree's crown, a bush. Each object
    /// in Blender is one, all its materials together; copies of a mesh without
    /// leaves of their own are parts of the whole object's, as leaves linked all
    /// over a tree are.
    Crown,
}

fn is_own(lit_as: &LitAs) -> bool {
    *lit_as == LitAs::Itself
}

fn is_off(switch: &bool) -> bool {
    !*switch
}

impl Leaves {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

// ---------------------------------------------------------------------------
// Both sides
// ---------------------------------------------------------------------------

/// What a [`NosMaterial`] knows of its surface's [`Leaves`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct SurfaceLeaves {
    /// The backs of its faces are drawn too.
    pub both_sides: bool,
    /// Its normals are those of something else ([`LitAs`]): they're the same on the
    /// back of a face, and shadows are looked up by the way the face looks.
    pub other_normals: bool,
    /// Its normals point out of a crown that's its object's, not its own
    /// ([`NosMaterial::crown`]): worked out as it's drawn, so copies of a mesh that
    /// are parts of a tree stay one mesh drawn together.
    pub crown: bool,
}

impl SurfaceLeaves {
    /// The shader's switches.
    pub(super) fn defs(self) -> &'static [&'static str] {
        match (self.both_sides, self.other_normals, self.crown) {
            (_, _, true) => &["NOS_OTHER_NORMALS", "NOS_CROWN"],
            (_, true, false) => &["NOS_OTHER_NORMALS"],
            (true, false, false) => &["NOS_TURN_BACKS"],
            (false, false, false) => &[],
        }
    }

    /// Which side of its faces isn't drawn.
    pub(super) fn left_out(self) -> Option<Face> {
        (!self.both_sides).then_some(Face::Back)
    }
}

// ---------------------------------------------------------------------------
// Lit as something else
// ---------------------------------------------------------------------------

/// The normals a mesh gets instead of its own.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum OtherNormals {
    /// All this way, in the mesh's own space.
    All(Vec3),
    /// Outwards from the middle of a crown: from the mesh's space to one where the
    /// crown is a ball of radius 1 around the origin ([`crown_of`]).
    Outwards(Affine3A),
}

/// From the space of a box to one where a crown as wide and high as it is a ball of
/// radius 1 around the origin.
pub(crate) fn crown_of(low: Vec3, high: Vec3) -> Affine3A {
    let (middle, half) = ((low + high) / 2.0, ((high - low) / 2.0).max(Vec3::splat(1e-3)));
    Affine3A::from_scale(half.recip()) * Affine3A::from_translation(-middle)
}

/// The way out of a crown at `place`, `to_crown` as [`OtherNormals::Outwards`]: as of
/// an ellipsoid with the crown's width and height, so a tall one's sides look
/// sideways. The shader does the same (`NOS_CROWN`).
pub(crate) fn out_of_crown(to_crown: &Affine3A, place: Vec3) -> Vec3 {
    (to_crown.matrix3.transpose() * to_crown.transform_point3a(place.into())).normalize_or(Vec3A::Y).into()
}

/// Gives a mesh these normals, and tangents that go with them if it has any.
pub(crate) fn with_normals(mesh: &mut Mesh, normals: OtherNormals) {
    let Some(VertexAttributeValues::Float32x3(places)) = mesh.attribute(Mesh::ATTRIBUTE_POSITION) else { return };
    let normals: Vec<Vec3> = match normals {
        OtherNormals::All(way) => vec![way.normalize_or(Vec3::Y); places.len()],
        OtherNormals::Outwards(to_crown) => places.iter().map(|place| out_of_crown(&to_crown, Vec3::from(*place))).collect(),
    };
    if let Some(VertexAttributeValues::Float32x4(tangents)) = mesh.attribute_mut(Mesh::ATTRIBUTE_TANGENT) {
        for (tangent, normal) in tangents.iter_mut().zip(&normals) {
            let along = Vec4::from(*tangent).truncate().reject_from_normalized(*normal);
            let along = along.try_normalize().unwrap_or_else(|| normal.any_orthonormal_vector());
            *tangent = along.extend(tangent[3]).to_array();
        }
    }
    mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, normals.iter().map(Vec3::to_array).collect::<Vec<_>>());
}

// ---------------------------------------------------------------------------
// Full far away
// ---------------------------------------------------------------------------

/// The least pixels across of the smaller copies that are used: in fewer, what's
/// there and what isn't can't be told apart. A leaf card that small on the screen is
/// a hundred metres away.
const LEAST_PIXELS: u32 = 8;

/// How much stronger or weaker than its neighbours a pixel of a smaller copy is made
/// at most, as a share: where everything has become one even grey, some of it is
/// still there and some isn't.
const GRAIN: f32 = 0.5;

/// The pictures [`keep_full`] made, by the one each is of, as long as a material uses
/// it; `None` for one it can't be made of.
#[derive(Default)]
pub(crate) struct Full(HashMap<AssetId<Image>, Option<Handle<Image>>>);

/// Gives materials with [`NosMaterial::full_texture_of`] that texture with smaller
/// copies as full as itself, once it's loaded, and again when its file changes.
pub(crate) fn keep_full(
    mut materials: ResMut<Assets<NosMaterial>>,
    mut images: ResMut<Assets<Image>>,
    mut events: EventReader<AssetEvent<Image>>,
    settings: Res<NosRenderSettings>,
    server: Res<AssetServer>,
    prepared: Res<PreparedTextures>,
    mut full: Local<Full>,
    mut being_prepared: Local<HashSet<AssetId<Image>>>,
) {
    // Prepared (`mipmap::prepare_textures`), which its picture here is made after: it
    // isn't made again for the `Modified` events of that, which come now or next frame.
    being_prepared.extend(prepared.0.iter().copied());
    let mut passed = HashSet::new();
    for event in events.read() {
        match event {
            // Its file was read (again).
            AssetEvent::LoadedWithDependencies { id } => {
                full.0.remove(id);
            }
            AssetEvent::Modified { id } if being_prepared.contains(id) => {
                passed.insert(*id);
            }
            // Changed in some other way.
            AssetEvent::Modified { id } => {
                full.0.remove(id);
            }
            _ => {}
        }
    }
    being_prepared.retain(|id| !passed.contains(id));
    // Without smaller copies there's nothing to keep full.
    let wanted: Vec<(AssetId<NosMaterial>, Handle<Image>)> = materials
        .iter()
        .filter_map(|(id, material)| Some((id, material.full_texture_of.clone()?)))
        .filter(|(_, source)| images.get(source).is_some_and(|image| !mipmap::is_waiting(source.id(), image, &server) && mipmap::wants_mipmaps(image, &settings)))
        .collect();
    // Those to make, each on a thread of the compute pool, side by side: a
    // level's arrive together.
    let mut to_make: Vec<AssetId<Image>> = wanted.iter().map(|(_, source)| source.id()).filter(|id| !full.0.contains_key(id)).collect();
    to_make.sort_unstable();
    to_make.dedup();
    let settings = &*settings;
    let pictures = ComputeTaskPool::get_or_init(TaskPool::default).scope(|scope| {
        for id in &to_make {
            let source = images.get(*id);
            scope.spawn(async move { source.and_then(|source| full_picture(source, mipmap::is_sharp(source, settings))) });
        }
    });
    let mut new = HashMap::new();
    for (id, picture) in to_make.into_iter().zip(pictures) {
        if picture.is_none() {
            warn!("A texture doesn't stay full far away: its picture is of a kind that can't be changed (PNG can)");
        }
        new.insert(id, picture.map(|picture| images.add(picture)));
    }
    let mut used = Full::default();
    for (id, source) in wanted {
        let made = full.0.get(&source.id()).or_else(|| new.get(&source.id())).cloned().flatten();
        used.0.insert(source.id(), made.clone());
        // Looked at first: `get_mut` alone marks the material changed.
        if made.is_some() && materials.get(id).is_some_and(|material| material.texture != made) {
            if let Some(material) = materials.get_mut(id) {
                material.texture = made;
            }
        }
    }
    *full = used;
}

/// A cut-out picture with smaller copies of which as much is there (half its alpha or
/// more) as of itself. Their colours are those of what's there, not of the holes
/// between: these are often black in the file, and would darken it far away.
/// Sharp up close when the texture itself is (`sharp`, [`super::mipmap::prepare_textures`]).
fn full_picture(source: &Image, sharp: bool) -> Option<Image> {
    if source.texture_descriptor.dimension != TextureDimension::D2 || source.texture_descriptor.size.depth_or_array_layers != 1 {
        return None;
    }
    let (size, own) = pixels(source)?;
    let to_light = |byte: u8| (byte as f32 / 255.0).powf(2.2);
    // Red, green, blue as light, and alpha.
    let mut levels = vec![Level {
        size,
        pixels: own.chunks_exact(4).map(|p| Vec4::new(to_light(p[0]), to_light(p[1]), to_light(p[2]), p[3] as f32 / 255.0)).collect(),
    }];
    while levels.last()?.size.max_element() > 1 {
        levels.push(levels.last()?.half());
    }
    let there = |pixel: &&Vec4| pixel.w >= 0.5;
    let share = levels[0].pixels.iter().filter(there).count() as f32 / levels[0].pixels.len() as f32;
    // Holes get the colour around them, from the next smaller copy that has one:
    // seen at the edges where pixels are blended.
    for i in (0..levels.len() - 1).rev() {
        let (bigger, smaller) = levels.split_at_mut(i + 1);
        bigger[i].fill_holes(&smaller[0]);
    }
    for level in &mut levels[1..] {
        level.add_grain();
    }
    let mut data = own;
    for (i, level) in levels.iter().enumerate() {
        let stronger = if i == 0 { 1.0 } else { level.strength_for(share) };
        let to_byte = |light: f32| (light.clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0).round() as u8;
        let bytes = level.pixels.iter().map(|p| {
            [to_byte(p.x), to_byte(p.y), to_byte(p.z), ((p.w * stronger).min(1.0) * 255.0).round() as u8]
        });
        if i == 0 {
            // The biggest stays as it is to the pixel, but for what's not there.
            for (pixel, new) in data.chunks_exact_mut(4).zip(bytes).filter(|(pixel, _)| pixel[3] == 0) {
                pixel[..3].copy_from_slice(&new[..3]);
            }
        } else {
            data.extend(bytes.flatten());
        }
    }
    let mut picture = Image::default();
    picture.texture_descriptor.size = source.texture_descriptor.size;
    picture.texture_descriptor.format = TextureFormat::Rgba8UnormSrgb;
    picture.texture_descriptor.mip_level_count = levels.len() as u32;
    picture.texture_descriptor.usage = TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST;
    picture.data = Some(data);
    let smallest = levels.iter().rposition(|level| level.size.min_element() >= LEAST_PIXELS).unwrap_or(0);
    // How it repeats, as set in Blender; else as the engine's textures do
    // (`default_plugins`). Not prepared yet, it may have none of its own.
    let own = match &source.sampler {
        ImageSampler::Descriptor(sampler) => sampler.clone(),
        ImageSampler::Default => ImageSamplerDescriptor {
            address_mode_u: ImageAddressMode::Repeat,
            address_mode_v: ImageAddressMode::Repeat,
            ..ImageSamplerDescriptor::nearest()
        },
    };
    picture.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        mag_filter: if sharp { ImageFilterMode::Nearest } else { ImageFilterMode::Linear },
        min_filter: ImageFilterMode::Linear,
        mipmap_filter: ImageFilterMode::Linear,
        lod_max_clamp: smallest as f32,
        ..own
    });
    Some(picture)
}

/// One size of a picture.
struct Level {
    size: UVec2,
    pixels: Vec<Vec4>,
}

impl Level {
    /// The pixel there, its edge repeated outside it.
    fn at(&self, x: u32, y: u32) -> Vec4 {
        self.pixels[(y.min(self.size.y - 1) * self.size.x + x.min(self.size.x - 1)) as usize]
    }

    fn places(&self) -> impl Iterator<Item = (u32, u32)> {
        let size = self.size;
        (0..size.y).flat_map(move |y| (0..size.x).map(move |x| (x, y)))
    }

    /// Half its size, each pixel's colour the average of what's there of it.
    fn half(&self) -> Self {
        let mut half = Self { size: (self.size / 2).max(UVec2::ONE), pixels: Vec::new() };
        half.pixels = half
            .places()
            .map(|(x, y)| {
                let of_it = [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(i, j)| self.at(x * 2 + i, y * 2 + j));
                let alpha: f32 = of_it.iter().map(|p| p.w).sum();
                let color: Vec3 = of_it.iter().map(|p| p.truncate() * p.w).sum();
                (color / alpha.max(f32::MIN_POSITIVE)).extend(alpha / 4.0)
            })
            .collect();
        half
    }

    /// Colours what isn't there at all as `smaller` is there.
    fn fill_holes(&mut self, smaller: &Self) {
        let places: Vec<(u32, u32)> = self.places().collect();
        for (pixel, (x, y)) in self.pixels.iter_mut().zip(places).filter(|(pixel, _)| pixel.w == 0.0) {
            *pixel = smaller.at(x / 2, y / 2).truncate().extend(0.0);
        }
    }

    /// Makes neighbouring pixels' alpha a little uneven ([`GRAIN`]), in the pattern
    /// colours dither in.
    fn add_grain(&mut self) {
        const ORDER: [f32; 16] = [0.0, 8.0, 2.0, 10.0, 12.0, 4.0, 14.0, 6.0, 3.0, 11.0, 1.0, 9.0, 15.0, 7.0, 13.0, 5.0];
        let places: Vec<(u32, u32)> = self.places().collect();
        // What's all there or not at all stays so.
        for (pixel, (x, y)) in self.pixels.iter_mut().zip(places).filter(|(pixel, _)| pixel.w > 0.0 && pixel.w < 1.0) {
            let order = ORDER[(y % 4 * 4 + x % 4) as usize];
            pixel.w = (pixel.w * (1.0 + GRAIN * ((order + 0.5) / 8.0 - 1.0))).min(1.0);
        }
    }

    /// How much of it is there with its alpha multiplied, blended between its pixels
    /// as the graphics card does.
    fn share_there(&self, stronger: f32) -> f32 {
        // Enough places on it to tell, without taking long for big ones.
        let each: u32 = if self.pixels.len() > 4096 { 2 } else { 4 };
        let alpha = |x: u32, y: u32| (self.at(x % self.size.x, y % self.size.y).w * stronger).min(1.0);
        let mut there = 0;
        for (x, y) in self.places() {
            let (a, b, c, d) = (alpha(x, y), alpha(x + 1, y), alpha(x, y + 1), alpha(x + 1, y + 1));
            for i in 0..each * each {
                let (u, v) = (((i % each) as f32 + 0.5) / each as f32, ((i / each) as f32 + 0.5) / each as f32);
                if (a + (b - a) * u) * (1.0 - v) + (c + (d - c) * u) * v >= 0.5 {
                    there += 1;
                }
            }
        }
        there as f32 / (self.pixels.len() as u32 * each * each) as f32
    }

    /// What to multiply its alpha by for `share` of it to be there.
    fn strength_for(&self, share: f32) -> f32 {
        if share <= 0.0 || share >= 1.0 {
            return 1.0;
        }
        // Powers of two.
        let (mut weak, mut strong) = (-6.0f32, 6.0f32);
        for _ in 0..10 {
            let between = (weak + strong) / 2.0;
            if self.share_there(between.exp2()) < share { weak = between } else { strong = between }
        }
        ((weak + strong) / 2.0).exp2()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::{asset::RenderAssetUsages, render::render_resource::Extent3d, transform::TransformSystem};

    /// Blades a pixel wide, every `apart` pixels, the holes between black.
    fn blades(size: u32, apart: u32) -> Image {
        let pixels = (0..size * size).flat_map(|i| if (i % size) % apart == 0 { [40, 200, 40, 255] } else { [0, 0, 0, 0] });
        let size = Extent3d { width: size, height: size, depth_or_array_layers: 1 };
        Image::new(size, TextureDimension::D2, pixels.collect(), TextureFormat::Rgba8UnormSrgb, RenderAssetUsages::default())
    }

    /// A picture's sizes as they're in its data.
    fn levels(image: &Image) -> Vec<Level> {
        let data = image.data.as_ref().unwrap();
        let (mut size, mut from, mut levels) = (image.size(), 0, Vec::new());
        for _ in 0..image.texture_descriptor.mip_level_count {
            let end = from + (size.x * size.y * 4) as usize;
            let pixels = data[from..end].chunks_exact(4).map(|p| Vec4::new(p[0] as f32, p[1] as f32, p[2] as f32, p[3] as f32) / 255.0);
            levels.push(Level { size, pixels: pixels.collect() });
            (size, from) = ((size / 2).max(UVec2::ONE), end);
        }
        assert_eq!(from, data.len());
        levels
    }

    #[test]
    fn a_thin_pattern_is_as_full_in_its_smaller_copies() {
        for apart in [3, 4, 5] {
            let own = blades(64, apart);
            let mut plain = own.clone();
            super::super::mipmap::add_mipmaps(&mut plain);
            assert!(levels(&plain)[2].share_there(1.0) < 0.05, "what it's for: {apart} apart they're soon gone");
            let full = full_picture(&own, true).unwrap();
            let share = levels(&own)[0].pixels.iter().filter(|p| p.w >= 0.5).count() as f32 / 4096.0;
            let ImageSampler::Descriptor(sampler) = &full.sampler else { panic!() };
            assert_eq!(sampler.lod_max_clamp, 3.0, "down to 8 pixels");
            let levels = levels(&full);
            assert_eq!(levels.len(), 7);
            for level in &levels[..4] {
                let now = level.share_there(1.0);
                assert!((now - share).abs() < 0.12, "{apart} apart at {}: {now}, it's {share}", level.size);
                // As bright as the blades, not mixed with the black between.
                assert!(level.pixels.iter().all(|p| p.y > 0.75 && p.x < 0.2), "{apart} apart at {}", level.size);
            }
            let (own, full) = (own.data.unwrap(), full.data.unwrap());
            for (own, full) in own.chunks_exact(4).zip(full.chunks_exact(4)) {
                assert!(own[3] == full[3] && (own[3] == 0 || own == full), "what's there stays to the pixel");
            }
        }
        // All there, or nothing: nothing to keep.
        for alpha in [0, 255] {
            let size = Extent3d { width: 16, height: 16, depth_or_array_layers: 1 };
            let plain = Image::new_fill(size, TextureDimension::D2, &[9, 9, 9, alpha], TextureFormat::Rgba8UnormSrgb, default());
            let full = full_picture(&plain, true).unwrap();
            assert!(full.data.unwrap().chunks_exact(4).all(|p| p[3] == alpha));
        }
    }

    /// As it's chosen in Properties: loaded from its file, prepared after
    /// ([`super::super::mipmap::prepare_textures`]); and loaded again.
    #[test]
    fn a_texture_from_a_file_stays_sharp_up_close_and_is_made_again() {
        use bevy::image::{CompressedImageFormats, ImageLoader};
        let folder = std::env::temp_dir().join(format!("nos_leaves_{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let write = |apart: u32| blades(16, apart).try_into_dynamic().unwrap().save(folder.join("blades.png")).unwrap();
        write(4);
        let mut app = App::new();
        let files = AssetPlugin { file_path: folder.to_string_lossy().into_owned(), watch_for_changes_override: Some(false), ..default() };
        app.add_plugins((MinimalPlugins, files))
            .init_asset::<Image>()
            .init_asset::<NosMaterial>()
            .register_asset_loader(ImageLoader::new(CompressedImageFormats::NONE))
            .init_resource::<NosRenderSettings>()
            .init_resource::<super::super::mipmap::PreparedTextures>()
            .init_resource::<super::super::texture_facts::TextureFiles>()
            .add_systems(Update, (super::super::mipmap::prepare_textures, keep_full).chain());
        let server = app.world().resource::<AssetServer>().clone();
        let texture = server.load::<Image>("blades.png");
        let cut_out = NosMaterial { texture: Some(texture.clone()), full_texture_of: Some(texture.clone()), alpha_mode: AlphaMode::Mask(0.5), ..default() };
        let material = app.world_mut().resource_mut::<Assets<NosMaterial>>().add(cut_out);
        // Its copy: its sampler, and the share of its first pixel there.
        let mut copy_once = |first: u8| {
            for _ in 0..400 {
                app.update();
                std::thread::sleep(std::time::Duration::from_millis(5));
                let world = app.world();
                let shown = world.resource::<Assets<NosMaterial>>().get(&material).unwrap().texture.clone().unwrap();
                let copy = world.resource::<Assets<Image>>().get(&shown).filter(|_| shown != texture);
                if let Some(copy) = copy.filter(|copy| copy.data.as_ref().unwrap()[3] == first) {
                    let ImageSampler::Descriptor(sampler) = copy.sampler.clone() else { panic!() };
                    return (sampler, shown.id());
                }
            }
            panic!("no copy made");
        };
        let (sampler, made) = copy_once(255);
        // What follows the load comes a little later, and changes nothing: not
        // made again as it's prepared (its smaller copies added).
        let (later, still) = (0..10).map(|_| copy_once(255)).last().unwrap();
        assert_eq!(made, still, "made once");
        for sampler in [sampler, later] {
            let as_wanted = (sampler.mag_filter, sampler.min_filter, sampler.address_mode_u, sampler.address_mode_v);
            use {ImageAddressMode::Repeat, ImageFilterMode::*};
            assert!(matches!(as_wanted, (Nearest, Linear, Repeat, Repeat)), "{as_wanted:?}");
        }
        // Its first pixel isn't there in the new picture: made again from it.
        let new = Image::new_fill(Extent3d { width: 16, height: 16, depth_or_array_layers: 1 }, TextureDimension::D2, &[0; 4], TextureFormat::Rgba8UnormSrgb, default());
        new.try_into_dynamic().unwrap().save(folder.join("blades.png")).unwrap();
        server.reload("blades.png");
        let (sampler, again) = copy_once(0);
        assert!(matches!(sampler.mag_filter, ImageFilterMode::Nearest) && again != made, "loaded again");
        let _ = std::fs::remove_dir_all(folder);
    }

    /// A tree that's moved takes its crown along: its leaves' light follows it.
    #[test]
    fn a_crown_follows_its_object() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, TransformPlugin, AssetPlugin::default())).init_asset::<NosMaterial>().add_systems(PostUpdate, hold_crowns.after(TransformSystem::TransformPropagate));
        let material = app.world_mut().resource_mut::<Assets<NosMaterial>>().add(NosMaterial::default());
        let to_crown = crown_of(Vec3::new(-1.0, 2.0, -1.0), Vec3::new(1.0, 6.0, 1.0));
        let tree = app.world_mut().spawn(Transform::from_xyz(10.0, 0.0, 0.0)).id();
        let leaf = InCrown { object: tree, to_crown };
        app.world_mut().spawn((ChildOf(tree), Transform::default(), MeshMaterial3d(material.clone()), leaf));
        // Where the crown's middle is in the world, as the shader has it.
        let middle = |app: &App| {
            let crown = app.world().resource::<Assets<NosMaterial>>().get(&material).unwrap().crown;
            crown.inverse().transform_point3(Vec3::ZERO)
        };
        app.update();
        assert!(middle(&app).abs_diff_eq(Vec3::new(10.0, 4.0, 0.0), 1e-4), "{}", middle(&app));
        app.world_mut().get_mut::<Transform>(tree).unwrap().translation = Vec3::new(-3.0, 1.0, 2.0);
        app.update();
        assert!(middle(&app).abs_diff_eq(Vec3::new(-3.0, 5.0, 2.0), 1e-4), "moved: {}", middle(&app));
    }

    #[test]
    fn normals_point_up_or_out_of_the_crown() {
        let mut crown = Mesh::from(Cuboid::new(2.0, 6.0, 2.0)).translated_by(Vec3::new(0.0, 5.0, 0.0));
        crown.generate_tangents().unwrap();
        let normals = |mesh: &Mesh| -> Vec<Vec3> {
            let Some(VertexAttributeValues::Float32x3(normals)) = mesh.attribute(Mesh::ATTRIBUTE_NORMAL) else { panic!() };
            normals.iter().map(|n| Vec3::from(*n)).collect()
        };
        with_normals(&mut crown, OtherNormals::Outwards(crown_of(Vec3::new(-1.0, 2.0, -1.0), Vec3::new(1.0, 8.0, 1.0))));
        let Some(VertexAttributeValues::Float32x3(places)) = crown.attribute(Mesh::ATTRIBUTE_POSITION) else { panic!() };
        for (place, normal) in places.iter().zip(normals(&crown)) {
            let out = Vec3::from(*place) - Vec3::Y * 5.0;
            assert!(normal.is_normalized() && (normal * out).min_element() > 0.0, "{normal} at {out}");
            assert!(normal.x.abs() > normal.y.abs(), "a tall crown's sides look sideways: {normal}");
        }
        with_normals(&mut crown, OtherNormals::All(Vec3::X * 3.0));
        assert!(normals(&crown).iter().all(|n| *n == Vec3::X));
        let Some(VertexAttributeValues::Float32x4(tangents)) = crown.attribute(Mesh::ATTRIBUTE_TANGENT) else { panic!() };
        for tangent in tangents {
            let along = Vec4::from(*tangent).truncate();
            assert!(along.is_normalized() && along.x.abs() < 1e-5 && tangent[3].abs() == 1.0, "{tangent:?}");
        }
    }

    #[test]
    fn it_is_saved_only_when_set() {
        use crate::look::Look;
        assert!(!ron::to_string(&Look { glow: true, ..default() }).unwrap().contains("leaves"));
        let look = Look { leaves: Leaves { lit_as: LitAs::Ground, ..default() }, ..default() };
        let written = ron::to_string(&look).unwrap();
        assert!(written.contains("leaves") && !written.contains("both_sides") && !written.contains("full"), "{written}");
        assert_eq!(ron::from_str::<Look>(&written).unwrap(), look);
        let copies = crate::copies::CopySettings { mesh: "Grass".into(), leaves: Some(look.leaves), ..default() };
        assert_eq!(ron::from_str::<crate::copies::CopySettings>(&ron::to_string(&copies).unwrap()).unwrap(), copies);
        assert!(!ron::to_string(&crate::copies::CopySettings::default()).unwrap().contains("leaves"));
    }
}
