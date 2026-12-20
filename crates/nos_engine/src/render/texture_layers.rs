//! Texture layers: up to three textures blended over a surface's own, where
//! they're painted in Blender (ground of grass, dirt and gravel; moss on a
//! wall). Unreal: a landscape material's Layer Blend, or a mesh material
//! blended by vertex colours.
//!
//! How much of each layer shows comes from the red, green and blue of either
//! * the mesh's painted vertex colours (a Colour Attribute). Lit per vertex the
//!   vertex colours are where baked light goes, so the painted ones are moved to
//!   an attribute of their own ([`PAINTED_WEIGHTS`]) on a copy of the mesh;
//! * or a mask, an image stretched once over the mesh's UV map.
//!
//! Where nothing is painted it's the surface's own texture. Which textures, how
//! often each repeats and the mask are the object's [`crate::look::Look`].
//!
//! A shader can be given at least 16 textures on any graphics card. Lit per pixel
//! Bevy's view takes 10 (11 with its decals, on cards that allow more anyway) and
//! a surface's own textures 3, so the layers are put together into one
//! array picture (14) and the mask is the 15th: maps of their own for the layers
//! would need another. Drawing without layers is another shader, which doesn't
//! read them.

use bevy::{
    asset::{LoadState, RenderAssetUsages},
    image::{ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor},
    platform::collections::HashMap,
    prelude::*,
    render::{
        mesh::{MeshVertexAttribute, MeshVertexBufferLayoutRef, VertexAttributeValues},
        render_resource::{
            Extent3d, RenderPipelineDescriptor, SpecializedMeshPipelineError, TextureDimension, TextureFormat,
            TextureViewDescriptor, TextureViewDimension, VertexFormat,
        },
    },
};

use super::{mipmap::{add_mipmaps, is_sharp, is_waiting, wants_mipmaps}, NosMaterial, NosRenderSettings};

/// How many textures can be blended over a surface's own: one for each of red,
/// green and blue.
pub const LAYERS: usize = 3;

/// How much of each layer is at a vertex, in red, green and blue; red is also how
/// much it sways, where that's painted ([`super::wind`]).
pub const PAINTED_WEIGHTS: MeshVertexAttribute =
    MeshVertexAttribute::new("NosPaintedWeights", 0x4e6f_7350_6169_6e74, VertexFormat::Unorm8x4);
/// Where `nos_vertex_lit.wgsl` reads them: after Bevy's own (0 to 7).
const PAINTED_WEIGHTS_LOCATION: u32 = 8;

/// A model's second Colour Attribute (glTF `COLOR_1`), which Bevy leaves out
/// ([`crate::models`]).
pub const SECOND_COLORS: MeshVertexAttribute =
    MeshVertexAttribute::new("NosSecondColors", 0x4e6f_7343_6f6c_6f31, VertexFormat::Unorm16x4);

/// The textures blended over a [`NosMaterial`]'s own.
#[derive(Clone, Debug, PartialEq)]
pub struct SurfaceLayers {
    /// Shown where red, green and blue are painted. Where one without a texture
    /// is painted, the surface's own shows.
    pub textures: [Option<Handle<Image>>; LAYERS],
    /// How often each repeats, times the mesh's own coordinates.
    pub tiling: [Vec2; LAYERS],
    /// Painted in an image instead of the mesh's vertex colours.
    pub mask: Option<Handle<Image>>,
}

impl Default for SurfaceLayers {
    fn default() -> Self {
        Self { textures: default(), tiling: [Vec2::ONE; LAYERS], mask: None }
    }
}

impl SurfaceLayers {
    /// As the shader reads them: how often each repeats, and 1 if it has a
    /// texture.
    pub(super) fn packed(&self) -> [Vec4; LAYERS] {
        std::array::from_fn(|i| self.tiling[i].extend(if self.textures[i].is_some() { 1.0 } else { 0.0 }).extend(0.0))
    }
}

/// Where a material's shader reads how much of each layer there is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(super) enum LayerWeights {
    /// No layers, or their textures are still loading.
    #[default]
    None,
    Painted,
    Mask,
}

impl LayerWeights {
    pub(super) fn of(material: &NosMaterial) -> Self {
        match (&material.layer_textures, &material.layer_mask) {
            (None, _) => Self::None,
            (_, None) => Self::Painted,
            (_, Some(_)) => Self::Mask,
        }
    }

    /// The shader's switches. A mesh without painted weights (`painted` false) is
    /// drawn with its own texture alone.
    pub(super) fn defs(self, painted: bool) -> &'static [&'static str] {
        match self {
            Self::Painted if painted => &["NOS_LAYERS"],
            Self::Mask => &["NOS_LAYERS", "NOS_LAYER_MASK"],
            _ => &[],
        }
    }
}

/// Puts a mesh's painted weights among what a shader is given for each vertex
/// (then with its switch `NOS_PAINTED`); false if it has none.
pub(super) fn read_painted(
    descriptor: &mut RenderPipelineDescriptor,
    layout: &MeshVertexBufferLayoutRef,
) -> Result<bool, SpecializedMeshPipelineError> {
    if !layout.0.contains(PAINTED_WEIGHTS) {
        return Ok(false);
    }
    let painted = layout.0.get_layout(&[PAINTED_WEIGHTS.at_shader_location(PAINTED_WEIGHTS_LOCATION)])?;
    if let Some(buffer) = descriptor.vertex.buffers.first_mut() {
        buffer.attributes.extend(painted.attributes);
    }
    Ok(true)
}

// ---------------------------------------------------------------------------
// Painted vertex colours
// ---------------------------------------------------------------------------

/// The mesh an object came with, while it shows a copy: one with its painted
/// colours moved, other normals, or light baked over it.
#[derive(Component, Clone, Debug)]
pub(crate) struct OwnMesh(pub Handle<Mesh>);

/// The colours painted on a mesh as it came from its file: its first Colour
/// Attribute, or its second if the first is white all over. Blender's exporter
/// puts a white one first when the material's nodes don't use the painted one,
/// as glTF would tint the surface with it.
pub(crate) fn painted_weights(mesh: &Mesh) -> Option<Vec<[u8; 4]>> {
    if let Some(VertexAttributeValues::Float32x4(first)) = mesh.attribute(Mesh::ATTRIBUTE_COLOR) {
        if first.iter().any(|c| c.iter().any(|v| *v < 0.999)) {
            let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
            return Some(first.iter().map(|c| c.map(byte)).collect());
        }
    }
    match mesh.attribute(SECOND_COLORS) {
        Some(VertexAttributeValues::Unorm16x4(second)) => Some(second.iter().map(|c| c.map(|v| (v / 257) as u8)).collect()),
        _ => None,
    }
}

/// Whether a mesh as it came from its file has a Colour Attribute, if only white.
pub(crate) fn has_colors(mesh: &Mesh) -> bool {
    mesh.contains_attribute(Mesh::ATTRIBUTE_COLOR) || mesh.contains_attribute(SECOND_COLORS)
}

/// The colours a mesh came with, for [`PAINTED_WEIGHTS`]: what's painted, or white
/// all over, which counts for what sways ([`super::wind`]); `None` without any.
pub(crate) fn colors(mesh: &Mesh) -> Option<VertexAttributeValues> {
    let white = || has_colors(mesh).then(|| vec![[255; 4]; mesh.count_vertices()]);
    painted_weights(mesh).or_else(white).map(VertexAttributeValues::Unorm8x4)
}

/// How much of each layer shows for what's painted: never more than all of it
/// together. Same as in `nos_vertex_lit.wgsl`.
pub(crate) fn shares(painted: Vec3, layers: &SurfaceLayers) -> Vec3 {
    let there = Vec3::from_array(std::array::from_fn(|i| if layers.textures[i].is_some() { painted[i] } else { 0.0 }));
    there / there.element_sum().max(1.0)
}

// ---------------------------------------------------------------------------
// The layers' pictures
// ---------------------------------------------------------------------------

/// What [`build_layers`] made, as long as a material uses it.
#[derive(Default)]
pub(crate) struct Built {
    textures: HashMap<[Option<AssetId<Image>>; LAYERS], Handle<Image>>,
    masks: HashMap<AssetId<Image>, Handle<Image>>,
}

/// Puts the layers' textures together into one picture for each material that
/// has some, once they're all loaded (until then it shows its own texture), and
/// again when one of their files changes. One that can't be read is left out.
pub(crate) fn build_layers(
    mut materials: ResMut<Assets<NosMaterial>>,
    mut images: ResMut<Assets<Image>>,
    mut events: EventReader<AssetEvent<Image>>,
    server: Res<AssetServer>,
    settings: Res<NosRenderSettings>,
    mut built: Local<Built>,
) {
    let layered: Vec<(AssetId<NosMaterial>, SurfaceLayers)> =
        materials.iter().filter_map(|(id, material)| Some((id, material.layers.clone()?))).collect();
    for event in events.read() {
        // Its file was read (again).
        let AssetEvent::LoadedWithDependencies { id } = event else { continue };
        built.textures.retain(|made_of, _| !made_of.contains(&Some(*id)));
        built.masks.remove(id);
    }
    if layered.is_empty() {
        *built = Built::default();
        return;
    }
    let mut used = Built::default();
    for (id, mut layers) in layered {
        let failed = |image: &Handle<Image>| {
            !images.contains(image) && server.get_load_state(image).is_none_or(|s| matches!(s, LoadState::Failed(_)))
        };
        let mut left_out = false;
        for source in layers.textures.iter_mut().chain([&mut layers.mask]) {
            if let Some(image) = source.take_if(|image| failed(image)) {
                let file = server.get_path(&image).map(|p| p.to_string()).unwrap_or_default();
                warn!("A texture layer is left out: {file} can't be read");
                left_out = true;
            }
        }
        if left_out {
            if let Some(material) = materials.get_mut(id) {
                material.layers = Some(layers.clone());
            }
        }
        let mut sources = layers.textures.iter().chain([&layers.mask]).flatten();
        if sources.any(|source| images.get(source).is_none_or(|image| is_waiting(source.id(), image, &server))) {
            continue; // still loading, or not prepared
        }
        let key = layers.textures.each_ref().map(|t| t.as_ref().map(Handle::id));
        let textures = key.iter().any(Option::is_some).then(|| {
            let made = used.textures.get(&key).or_else(|| built.textures.get(&key)).cloned();
            let made = made.unwrap_or_else(|| {
                let picture = layer_picture(key.map(|id| images.get(id?)), &settings);
                images.add(picture)
            });
            used.textures.insert(key, made.clone());
            made
        });
        let mask = layers.mask.as_ref().map(|mask| {
            let made = used.masks.get(&mask.id()).or_else(|| built.masks.get(&mask.id())).cloned();
            let made = made.unwrap_or_else(|| {
                let picture = images.get(mask).map(mask_picture).unwrap_or_default();
                images.add(picture)
            });
            used.masks.insert(mask.id(), made.clone());
            made
        });
        // Looked at first: `get_mut` alone marks the material changed.
        if materials.get(id).is_some_and(|m| m.layer_textures != textures || m.layer_mask != mask) {
            if let Some(material) = materials.get_mut(id) {
                (material.layer_textures, material.layer_mask) = (textures, mask);
            }
        }
    }
    *built = used;
}

/// A picture as it is in its file, without smaller copies: its size and four
/// bytes a pixel.
pub(super) fn pixels(image: &Image) -> Option<(UVec2, Vec<u8>)> {
    let size = image.size();
    let bytes = (size.x * size.y * 4) as usize;
    if matches!(image.texture_descriptor.format, TextureFormat::Rgba8UnormSrgb | TextureFormat::Rgba8Unorm) {
        return Some((size, image.data.as_ref()?.get(..bytes)?.to_vec()));
    }
    Some((size, image.convert(TextureFormat::Rgba8UnormSrgb)?.data?))
}

/// The layers' textures as one array picture: each a layer, all as big as the
/// biggest (a smaller one's pixels drawn larger, so it looks the same), with
/// their smaller copies for the distance. Black for a layer without one.
fn layer_picture(sources: [Option<&Image>; LAYERS], settings: &NosRenderSettings) -> Image {
    // One picture is filtered one way: as the first layer that's there.
    let first = sources.iter().flatten().next();
    let sharp = first.map_or(settings.force_nearest_textures, |first| is_sharp(first, settings));
    let mipmaps = first.map_or(settings.mipmaps, |first| wants_mipmaps(first, settings));
    let sources = sources.map(|source| {
        let read = source.and_then(pixels);
        if source.is_some() && read.is_none() {
            warn!("A texture layer is black: its picture is of a kind that can't be blended (PNG and JPG can)");
        }
        read
    });
    let size = sources.iter().flatten().fold(UVec2::ONE, |size, (other, _)| size.max(*other));
    let extent = Extent3d { width: size.x, height: size.y, depth_or_array_layers: 1 };
    let mut data = Vec::new();
    let mut mips = 1;
    for source in sources {
        let same_size = match source {
            None => [0, 0, 0, 255].repeat((size.x * size.y) as usize),
            Some((own, pixels)) if own == size => pixels,
            Some((own, pixels)) => {
                let at = |x: u32, y: u32| ((y * own.y / size.y * own.x + x * own.x / size.x) * 4) as usize;
                (0..size.y).flat_map(|y| (0..size.x).map(move |x| at(x, y))).flat_map(|i| pixels[i..i + 4].to_vec()).collect()
            }
        };
        let format = TextureFormat::Rgba8UnormSrgb;
        let mut layer = Image::new(extent, TextureDimension::D2, same_size, format, RenderAssetUsages::default());
        if mipmaps {
            add_mipmaps(&mut layer);
        }
        mips = layer.texture_descriptor.mip_level_count;
        data.extend(layer.data.unwrap_or_default());
    }
    let mut picture = Image::default();
    picture.texture_descriptor.size = Extent3d { depth_or_array_layers: LAYERS as u32, ..extent };
    picture.texture_descriptor.format = TextureFormat::Rgba8UnormSrgb;
    picture.texture_descriptor.mip_level_count = mips;
    picture.texture_view_descriptor =
        Some(TextureViewDescriptor { dimension: Some(TextureViewDimension::D2Array), ..default() });
    picture.data = Some(data);
    // Filtered as other textures (`mipmap::prepare_textures`).
    let far = if mips > 1 || !sharp { ImageFilterMode::Linear } else { ImageFilterMode::Nearest };
    picture.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::Repeat,
        address_mode_v: ImageAddressMode::Repeat,
        mag_filter: if sharp { ImageFilterMode::Nearest } else { ImageFilterMode::Linear },
        min_filter: far,
        mipmap_filter: far,
        ..default()
    });
    picture
}

/// A mask, its numbers as they are in its file (Blender: Non-Color) and smooth
/// between its pixels, as it's stretched over the whole surface. A copy: the
/// file may also be loaded as a colour texture (a thumbnail).
fn mask_picture(source: &Image) -> Image {
    let (size, data) = pixels(source).unwrap_or_else(|| {
        warn!("A mask is empty: its picture is of a kind that can't be used (PNG and JPG can)");
        (UVec2::ONE, vec![0; 4])
    });
    let extent = Extent3d { width: size.x, height: size.y, depth_or_array_layers: 1 };
    let mut mask = Image::new(extent, TextureDimension::D2, data, TextureFormat::Rgba8Unorm, RenderAssetUsages::default());
    add_mipmaps(&mut mask);
    mask.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor::linear());
    mask
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::render::{mesh::PrimitiveTopology, render_resource::TextureFormat};

    fn plain(size: u32, color: [u8; 4], format: TextureFormat) -> Image {
        let extent = Extent3d { width: size, height: size, depth_or_array_layers: 1 };
        Image::new_fill(extent, TextureDimension::D2, &color, format, RenderAssetUsages::default())
    }

    fn mesh(first: Option<Vec<[f32; 4]>>, second: Option<Vec<[u16; 4]>>) -> Mesh {
        let mut mesh = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
            .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, vec![[0.0f32; 3]; 3]);
        if let Some(first) = first {
            mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, first);
        }
        if let Some(second) = second {
            mesh.insert_attribute(SECOND_COLORS, VertexAttributeValues::Unorm16x4(second));
        }
        mesh
    }

    #[test]
    fn painted_colours_are_found_whichever_way_blender_wrote_them() {
        let (red, white) = ([1.0, 0.0, 0.0, 1.0], [1.0; 4]);
        let painted = Some(vec![[255, 0, 0, 255]; 3]);
        assert_eq!(painted_weights(&mesh(Some(vec![red; 3]), None)), painted, "used by the material");
        let second = vec![[65535, 0, 0, 65535]; 3];
        assert_eq!(painted_weights(&mesh(Some(vec![white; 3]), Some(second.clone()))), painted, "not used: second, after a white one");
        let green = Some(vec![[0.0, 0.5, 0.0, 1.0]; 3]);
        assert_eq!(painted_weights(&mesh(green, Some(second))).unwrap()[0], [0, 128, 0, 255], "two: the first");
        assert_eq!(painted_weights(&mesh(None, None)), None);
        assert_eq!(painted_weights(&mesh(Some(vec![white; 3]), None)), None, "white all over isn't painted");
        // But for what sways it's colour all the same.
        let white = mesh(Some(vec![white; 3]), None);
        assert!(has_colors(&white) && !has_colors(&mesh(None, None)) && colors(&mesh(None, None)).is_none());
        assert!(matches!(colors(&white), Some(VertexAttributeValues::Unorm8x4(all)) if all == [[255; 4]; 3]));
    }

    #[test]
    fn layers_never_show_more_than_all_of_themselves() {
        let some = Some(Handle::default());
        let layers = SurfaceLayers { textures: [some.clone(), None, some], ..default() };
        assert_eq!(shares(Vec3::new(0.25, 1.0, 0.5), &layers), Vec3::new(0.25, 0.0, 0.5), "none for green: its own shows");
        assert_eq!(shares(Vec3::ONE, &layers), Vec3::new(0.5, 0.0, 0.5));
        assert_eq!(layers.packed()[1].z, 0.0);
        assert_eq!(layers.packed()[2], Vec4::new(1.0, 1.0, 1.0, 0.0));
    }

    #[test]
    fn layers_of_any_size_and_kind_are_one_picture() {
        // 2 x 2 red and green, and a grey PNG of one pixel, read as one channel.
        let mut small = plain(2, [255, 0, 0, 255], TextureFormat::Rgba8UnormSrgb);
        small.data.as_mut().unwrap()[4..8].copy_from_slice(&[0, 255, 0, 255]);
        let mut grey = plain(1, [0; 4], TextureFormat::Rgba8Unorm);
        grey.texture_descriptor.format = TextureFormat::R8Unorm;
        grey.data = Some(vec![90]);
        let big = plain(4, [0, 0, 200, 255], TextureFormat::Rgba8UnormSrgb);
        let settings = NosRenderSettings::default();
        let picture = layer_picture([Some(&small), Some(&grey), Some(&big)], &settings);
        assert_eq!(picture.texture_descriptor.size, Extent3d { width: 4, height: 4, depth_or_array_layers: 3 });
        assert_eq!(picture.texture_descriptor.mip_level_count, 3);
        let data = picture.data.as_ref().unwrap();
        let layer = (16 + 4 + 1) * 4;
        assert_eq!(data.len(), layer * 3, "each with its smaller copies after it");
        assert_eq!(data[..16], [255, 0, 0, 255, 255, 0, 0, 255, 0, 255, 0, 255, 0, 255, 0, 255], "its pixels drawn twice as big");
        assert_eq!(data[layer..layer + 4], [90, 90, 90, 255]);
        assert_eq!(data[layer * 3 - 4..], [0, 0, 200, 255], "the last one's smallest");
        let ImageSampler::Descriptor(sampler) = &picture.sampler else { panic!() };
        assert!(matches!((&sampler.mag_filter, &sampler.address_mode_u), (ImageFilterMode::Nearest, ImageAddressMode::Repeat)));
        let plain_settings = NosRenderSettings { mipmaps: false, ..settings };
        let picture = layer_picture([None, None, Some(&big)], &plain_settings);
        assert_eq!((picture.texture_descriptor.mip_level_count, picture.data.unwrap()[0]), (1, 0), "black for none");
    }

    #[test]
    fn a_mask_is_read_as_numbers() {
        // With its smaller copies added, as any loaded picture's.
        let mut source = plain(2, [128, 0, 0, 255], TextureFormat::Rgba8UnormSrgb);
        add_mipmaps(&mut source);
        let mask = mask_picture(&source);
        assert_eq!(mask.texture_descriptor.format, TextureFormat::Rgba8Unorm);
        assert_eq!(mask.data.as_ref().unwrap()[0], 128);
        assert_eq!(mask.data.as_ref().unwrap().len(), (4 + 1) * 4);
    }

    #[test]
    fn a_material_gets_its_layers_once_they_are_loaded_and_shares_them() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default()))
            .init_asset::<Image>()
            .init_asset::<NosMaterial>()
            .insert_resource(NosRenderSettings::default())
            .add_systems(Update, build_layers);
        let mut images = app.world_mut().resource_mut::<Assets<Image>>();
        let dirt = images.add(plain(2, [100, 60, 30, 255], TextureFormat::Rgba8UnormSrgb));
        let gone = app.world().resource::<AssetServer>().load::<Image>("not_there.png");
        let layers = |textures| Some(SurfaceLayers { textures, ..default() });
        let mut add = |textures| app.world_mut().resource_mut::<Assets<NosMaterial>>().add(NosMaterial { layers: layers(textures), ..default() });
        let one = add([Some(dirt.clone()), None, None]);
        let same = add([Some(dirt.clone()), None, None]);
        let broken = add([Some(gone), Some(dirt.clone()), None]);
        app.update();
        let get = |app: &App, id: &Handle<NosMaterial>| app.world().resource::<Assets<NosMaterial>>().get(id).unwrap().clone();
        let picture = get(&app, &one).layer_textures.expect("its layers");
        assert_eq!(get(&app, &same).layer_textures, Some(picture.clone()), "made once");
        assert_eq!(LayerWeights::of(&get(&app, &one)), LayerWeights::Painted);
        // A file that isn't there is left out, the others show.
        for _ in 0..200 {
            if get(&app, &broken).layer_textures.is_some() {
                break;
            }
            app.update();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let material = get(&app, &broken);
        assert!(material.layer_textures.is_some() && material.layers.unwrap().textures[0].is_none());

        // Its file changed: made again.
        app.world_mut().send_event(AssetEvent::LoadedWithDependencies { id: dirt.id() });
        app.update();
        assert_ne!(get(&app, &one).layer_textures, Some(picture));
    }
}
