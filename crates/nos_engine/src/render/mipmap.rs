//! Filtering of textures loaded from files: blocky up close, smooth far away.

use bevy::{
    asset::AssetPath,
    image::{ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor},
    platform::collections::HashSet,
    prelude::*,
    render::render_resource::{TextureDimension, TextureFormat},
    tasks::{ComputeTaskPool, TaskPool},
};

use super::{texture_facts::TextureFiles, NosRenderSettings};
use crate::import::{self, ImportSettings, Mipmaps, ModelImports, TextureFilter, TextureHolds, TextureQuality, MODEL_EXTENSIONS};

/// Runs once each time a texture is loaded: also again, when its file or its
/// model's changes while the editor runs. Ones made in code (videos, the screen)
/// are left alone. A level's textures arrive together: each is prepared on a
/// thread of the compute pool, side by side (Unreal builds mipmaps on many
/// threads too, as it imports). Each with the import settings of its file, or of the
/// model's file it's inside of ([`crate::import`]), over the project's.
pub(super) fn prepare_textures(
    mut events: EventReader<AssetEvent<Image>>,
    settings: Res<NosRenderSettings>,
    server: Res<AssetServer>,
    mut images: ResMut<Assets<Image>>,
    mut prepared: Local<HashSet<AssetId<Image>>>,
    mut done: ResMut<PreparedTextures>,
    models: Option<Res<ModelImports>>,
    mut files: ResMut<TextureFiles>,
) {
    done.0.clear();
    let mut pictures: Vec<(AssetId<Image>, AssetPath<'static>, Image)> = Vec::new();
    for event in events.read() {
        let id = match event {
            AssetEvent::Added { id } => {
                prepared.insert(*id);
                *id
            }
            // Comes with each load, the first time before `Added`.
            AssetEvent::LoadedWithDependencies { id } if prepared.contains(id) => *id,
            AssetEvent::Removed { id } => {
                prepared.remove(id);
                files.forget(*id);
                continue;
            }
            _ => continue,
        };
        if pictures.iter().any(|(taken, ..)| *taken == id) || images.get(id).is_none_or(is_prepared) {
            continue;
        }
        let Some(path) = server.get_path(id).map(AssetPath::into_owned) else { continue };
        // Taken out while it's worked on, and put back after.
        let Some(image) = images.get_mut(id) else { continue };
        pictures.push((id, path, std::mem::take(image)));
    }
    // (Before Largest Side.)
    let sizes: Vec<UVec2> = pictures.iter().map(|(_, _, image)| image.size()).collect();
    let pool = ComputeTaskPool::get_or_init(TaskPool::default);
    pool.scope(|scope| {
        for (_, path, image) in &mut pictures {
            let (settings, server, models) = (&settings, &server, models.as_deref());
            scope.spawn(async move {
                let (quality, holds) = settings_of(path, server, models);
                prepare(image, settings, &quality, holds, path);
            });
        }
    });
    for ((id, _, image), as_read) in pictures.into_iter().zip(sizes) {
        if let Some(slot) = images.get_mut(id) {
            *slot = image;
            done.0.push(id);
            files.prepared(id, as_read);
        }
    }
}

/// An app that reads pictures prepares them as the engine does, with what's made of them.
#[cfg(test)]
pub(crate) fn prepare_for_tests(app: &mut App) {
    let all = (prepare_textures, super::texture_layers::build_layers, super::leaves::keep_full);
    app.init_asset::<super::NosMaterial>().init_resource::<PreparedTextures>().init_resource::<TextureFiles>().add_systems(Update, all.chain());
}

/// The textures [`prepare_textures`] prepared this frame. Their `Modified`
/// events follow: what only reads their pixels can let those pass, as their
/// own pixels stay as they were (smaller copies are added after them).
#[derive(Resource, Default)]
pub(crate) struct PreparedTextures(pub Vec<AssetId<Image>>);

/// The import settings of a texture: those of its file, or of the model's it's in
/// (what it holds is then the model's to say).
fn settings_of(path: &AssetPath<'static>, server: &AssetServer, models: Option<&ModelImports>) -> (TextureQuality, TextureHolds) {
    let file = path.path().to_string_lossy();
    let in_model = file.rsplit_once('.').is_some_and(|(_, ending)| MODEL_EXTENSIONS.iter().any(|e| ending.eq_ignore_ascii_case(e)));
    if in_model {
        return (models.map(|models| models.at(path).textures).unwrap_or_default(), default());
    }
    match import::of_file(server, &path.clone().without_label().into_owned()) {
        Some(ImportSettings::Texture(texture)) => (texture.quality(), texture.holds),
        _ => default(),
    }
}

/// No bigger than its import settings allow, smaller copies (theirs, or Project
/// Settings > Rendering > Mipmaps) and, if blocky (theirs, or Sharp Textures there),
/// sharp up close and smooth far away.
fn prepare(image: &mut Image, settings: &NosRenderSettings, own: &TextureQuality, holds: TextureHolds, path: &AssetPath) {
    let format = holds.format(image.texture_descriptor.format);
    image.texture_descriptor.format = format;
    if own.largest > 0 && !shrink(image, own.largest) {
        warn!("{path} stays as big as it is: a picture of its kind can't be made smaller here (PNG and JPG can)");
    }
    let wants_copies = match own.mipmaps {
        Mipmaps::Project => settings.mipmaps,
        Mipmaps::On => true,
        Mipmaps::Off => false,
    };
    image.texture_descriptor.label = Some(if wants_copies { PREPARED } else { PREPARED_ALONE });
    let mipped = wants_copies && add_mipmaps(image);
    let near = match own.filter {
        TextureFilter::Project if !settings.force_nearest_textures => return,
        TextureFilter::Project | TextureFilter::Blocky => ImageFilterMode::Nearest,
        TextureFilter::Smooth => ImageFilterMode::Linear,
    };
    let mut sampler = match &image.sampler {
        // Keep how it repeats, as set in Blender.
        ImageSampler::Descriptor(sampler) => sampler.clone(),
        ImageSampler::Default => ImageSamplerDescriptor {
            address_mode_u: ImageAddressMode::Repeat,
            address_mode_v: ImageAddressMode::Repeat,
            ..default()
        },
    };
    let far = if mipped { ImageFilterMode::Linear } else { near };
    sampler.mag_filter = near;
    sampler.min_filter = far;
    sampler.mipmap_filter = far;
    image.sampler = ImageSampler::Descriptor(sampler);
}

/// A prepared texture's label (also in a graphics debugger).
const PREPARED: &str = "texture";
/// One that's meant to have no smaller copies.
const PREPARED_ALONE: &str = "texture without mipmaps";

/// [`prepare_textures`] has prepared it: again, it would find no smaller copies to
/// make and leave them unused. Two loads close together give two events for the last
/// one's picture.
fn is_prepared(image: &Image) -> bool {
    matches!(image.texture_descriptor.label, Some(PREPARED | PREPARED_ALONE))
}

/// Whether a picture from a file is still to be prepared ([`prepare_textures`]), as it is
/// for a frame after it's loaded. What's made of it waits: how it's made is said by its
/// file's import settings, which are in it then.
pub(super) fn is_waiting(id: AssetId<Image>, image: &Image, server: &AssetServer) -> bool {
    !is_prepared(image) && server.get_path(id).is_some()
}

/// Whether smaller copies are to be made of a texture: as its file's import settings
/// say, if it's prepared, else as the project's.
pub(super) fn wants_mipmaps(image: &Image, settings: &NosRenderSettings) -> bool {
    match image.texture_descriptor.label {
        Some(PREPARED) => true,
        Some(PREPARED_ALONE) => false,
        _ => settings.mipmaps,
    }
}

/// Whether a texture's pixels are seen up close: as it was prepared, else as the
/// project's are.
pub(super) fn is_sharp(image: &Image, settings: &NosRenderSettings) -> bool {
    match &image.sampler {
        ImageSampler::Descriptor(sampler) if is_prepared(image) => matches!(sampler.mag_filter, ImageFilterMode::Nearest),
        _ => settings.force_nearest_textures,
    }
}

/// Whether a picture is of the kind smaller ones are made of here: 8 bits a channel.
fn can_be_halved(image: &Image) -> bool {
    let descriptor = &image.texture_descriptor;
    let pixels = descriptor.size.width as usize * descriptor.size.height as usize;
    matches!(descriptor.format, TextureFormat::Rgba8UnormSrgb | TextureFormat::Rgba8Unorm)
        && descriptor.dimension == TextureDimension::D2
        && descriptor.size.depth_or_array_layers == 1
        && descriptor.mip_level_count == 1
        && image.data.as_ref().is_some_and(|data| data.len() == pixels * 4)
}

/// Halves a picture until neither side is longer than `largest`; false if it can't be.
fn shrink(image: &mut Image, largest: u32) -> bool {
    let size = image.texture_descriptor.size;
    let (mut width, mut height) = (size.width as usize, size.height as usize);
    if width.max(height) <= largest as usize {
        return true;
    }
    if !can_be_halved(image) {
        return false;
    }
    let halve = Halve::new(image.texture_descriptor.format);
    let Some(mut data) = image.data.take() else { return false };
    while width.max(height) > largest.max(1) as usize {
        data = halve.smaller(&data, width, height);
        (width, height) = half(width, height);
    }
    image.texture_descriptor.size.width = width as u32;
    image.texture_descriptor.size.height = height as u32;
    image.data = Some(data);
    true
}

fn half(width: usize, height: usize) -> (usize, usize) {
    ((width / 2).max(1), (height / 2).max(1))
}

/// Makes pictures half as big. Colour textures (sRGB) are averaged as light, or fine
/// patterns get darker far away; data such as normal and roughness / metal maps
/// (linear) as the numbers they hold.
struct Halve {
    to_linear: Vec<f32>,
    to_srgb: Vec<u8>,
}

impl Halve {
    fn new(format: TextureFormat) -> Self {
        let gamma = if format == TextureFormat::Rgba8UnormSrgb { 2.2 } else { 1.0 };
        Self {
            to_linear: (0..256).map(|v| (v as f32 / 255.0).powf(gamma)).collect(),
            to_srgb: (0..=4095).map(|v| ((v as f32 / 4095.0).powf(1.0 / gamma) * 255.0).round() as u8).collect(),
        }
    }

    fn smaller(&self, data: &[u8], width: usize, height: usize) -> Vec<u8> {
        let (w, h) = half(width, height);
        let mut smaller = Vec::with_capacity(w * h * 4);
        for y in 0..h {
            let rows = [(y * 2).min(height - 1), (y * 2 + 1).min(height - 1)];
            for x in 0..w {
                let columns = [(x * 2).min(width - 1), (x * 2 + 1).min(width - 1)];
                let mut sum = [0.0; 4];
                for row in rows {
                    for column in columns {
                        let pixel = (row * width + column) * 4;
                        for channel in 0..3 {
                            sum[channel] += self.to_linear[data[pixel + channel] as usize];
                        }
                        sum[3] += data[pixel + 3] as f32;
                    }
                }
                for value in &sum[..3] {
                    smaller.push(self.to_srgb[(value / 4.0 * 4095.0) as usize]);
                }
                smaller.push((sum[3] / 4.0) as u8);
            }
        }
        smaller
    }
}

/// Appends copies of half the size, down to 1x1.
pub(super) fn add_mipmaps(image: &mut Image) -> bool {
    if !can_be_halved(image) {
        return false;
    }
    let size = image.texture_descriptor.size;
    let (mut width, mut height) = (size.width as usize, size.height as usize);
    let halve = Halve::new(image.texture_descriptor.format);
    let Some(data) = image.data.as_mut() else { return false };
    let mut from = 0;
    while width > 1 || height > 1 {
        let smaller = halve.smaller(&data[from..], width, height);
        from = data.len();
        data.extend(smaller);
        (width, height) = half(width, height);
        image.texture_descriptor.mip_level_count += 1;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::{asset::RenderAssetUsages, render::render_resource::Extent3d};

    #[test]
    fn mipmaps_shrink_to_one_pixel_and_keep_brightness() {
        // A 6x3 black and white checker: odd sizes happen too.
        let pixels = (0..18).flat_map(|i| if (i % 6 + i / 6) % 2 == 0 { [255u8; 4] } else { [0, 0, 0, 255] });
        let size = Extent3d { width: 6, height: 3, depth_or_array_layers: 1 };
        let mut image = Image::new(
            size,
            TextureDimension::D2,
            pixels.collect(),
            TextureFormat::Rgba8UnormSrgb,
            RenderAssetUsages::default(),
        );
        assert!(add_mipmaps(&mut image));
        assert_eq!(image.texture_descriptor.mip_level_count, 3); // 6x3, 3x1, 1x1
        let data = image.data.as_ref().unwrap();
        assert_eq!(data.len(), (18 + 3 + 1) * 4);
        // Half the light is 186 in sRGB, not 127.
        assert!((185..=187).contains(&data[18 * 4]), "{}", data[18 * 4]);
        assert_eq!(data[18 * 4 + 3], 255);
    }

    #[test]
    fn maps_get_mipmaps_of_the_numbers_they_hold() {
        // A normal map's flat blue beside a tilted one: half way is half way.
        let pixels = [[128u8, 128, 255, 255], [255, 128, 128, 255]].repeat(2).concat();
        let size = Extent3d { width: 2, height: 2, depth_or_array_layers: 1 };
        let mut image =
            Image::new(size, TextureDimension::D2, pixels, TextureFormat::Rgba8Unorm, RenderAssetUsages::default());
        assert!(add_mipmaps(&mut image));
        let data = image.data.as_ref().unwrap();
        let small = &data[4 * 4..];
        assert!((191..=192).contains(&small[0]) && (191..=192).contains(&small[2]), "{small:?}");
        assert!((127..=128).contains(&small[1]), "{small:?}");
    }

    /// A level's textures arrive together: each prepared as it would be alone.
    #[test]
    fn textures_that_arrive_together_are_each_prepared() {
        use bevy::image::{CompressedImageFormats, ImageLoader};
        let folder = std::env::temp_dir().join(format!("nos_mipmaps_{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let sizes = [(4, 4, 3), (16, 8, 5), (2, 32, 6), (1, 1, 1), (64, 64, 7)];
        let pictures: Vec<Image> = sizes
            .iter()
            .enumerate()
            .map(|(i, &(width, height, _))| {
                let pixels = (0..width * height).flat_map(|p| [(p * 37 + i as u32 * 11) as u8, (p * 13) as u8, 200, 255]).collect();
                let size = Extent3d { width, height, depth_or_array_layers: 1 };
                Image::new(size, TextureDimension::D2, pixels, TextureFormat::Rgba8UnormSrgb, RenderAssetUsages::default())
            })
            .collect();
        for (i, picture) in pictures.iter().enumerate() {
            picture.clone().try_into_dynamic().unwrap().save(folder.join(format!("{i}.png"))).unwrap();
        }
        let mut app = App::new();
        let files = AssetPlugin { file_path: folder.to_string_lossy().into_owned(), watch_for_changes_override: Some(false), ..default() };
        app.add_plugins((MinimalPlugins, files))
            .init_asset::<Image>()
            .register_asset_loader(ImageLoader::new(CompressedImageFormats::NONE))
            .init_resource::<NosRenderSettings>()
            .init_resource::<PreparedTextures>()
            .init_resource::<TextureFiles>()
            .add_systems(Update, prepare_textures);
        let server = app.world().resource::<AssetServer>().clone();
        let handles: Vec<Handle<Image>> = (0..sizes.len()).map(|i| server.load(format!("{i}.png"))).collect();
        let mut together = 0;
        for _ in 0..400 {
            app.update();
            together = together.max(app.world().resource::<PreparedTextures>().0.len());
            let images = app.world().resource::<Assets<Image>>();
            if handles.iter().all(|h| images.get(h).is_some_and(|i| matches!(i.sampler, ImageSampler::Descriptor(_)))) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        app.update();
        let images = app.world().resource::<Assets<Image>>();
        for ((handle, picture), &(_, _, levels)) in handles.iter().zip(pictures).zip(&sizes) {
            let mut alone = picture;
            add_mipmaps(&mut alone);
            let prepared = images.get(handle).unwrap();
            assert_eq!(prepared.texture_descriptor.mip_level_count, levels);
            assert_eq!(prepared.data, alone.data, "{handle:?} as prepared alone");
            assert!(matches!(&prepared.sampler, ImageSampler::Descriptor(s) if matches!(s.mag_filter, ImageFilterMode::Nearest)));
        }
        assert!(together >= 1, "said which were prepared");
        let _ = std::fs::remove_dir_all(folder);
    }

    #[test]
    fn a_texture_let_go_of_is_forgotten_by_tools() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default()))
            .init_asset::<Image>()
            .init_resource::<NosRenderSettings>()
            .init_resource::<PreparedTextures>()
            .init_resource::<TextureFiles>()
            .add_systems(Update, prepare_textures);
        let image = Image::new_fill(Extent3d { width: 2, height: 2, depth_or_array_layers: 1 }, TextureDimension::D2, &[9, 9, 9, 255], TextureFormat::Rgba8UnormSrgb, RenderAssetUsages::default());
        let id = app.world_mut().resource_mut::<Assets<Image>>().add(image).id();
        app.world_mut().resource_mut::<TextureFiles>().prepared(id, UVec2::splat(2));
        app.update();
        assert!(app.world().resource::<TextureFiles>().of(id).is_some());
        app.world_mut().resource_mut::<Assets<Image>>().remove(id);
        (0..2).for_each(|_| app.update());
        assert_eq!(app.world().resource::<TextureFiles>().of(id), None);
    }

    #[test]
    fn a_texture_loaded_again_is_prepared_again() {
        use bevy::image::{CompressedImageFormats, ImageLoader};
        let folder = std::env::temp_dir().join(format!("nos_mipmap_{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        const SMALL: Extent3d = Extent3d { width: 4, height: 4, depth_or_array_layers: 1 };
        const FORMAT: TextureFormat = TextureFormat::Rgba8UnormSrgb;
        let write = |red: u8| {
            let image = Image::new_fill(SMALL, TextureDimension::D2, &[red, 0, 0, 255], FORMAT, RenderAssetUsages::default());
            image.try_into_dynamic().unwrap().save(folder.join("grass.png")).unwrap();
        };
        write(50);
        let mut app = App::new();
        let files = AssetPlugin { file_path: folder.to_string_lossy().into_owned(), watch_for_changes_override: Some(false), ..default() };
        app.add_plugins((MinimalPlugins, files))
            .init_asset::<Image>()
            .register_asset_loader(ImageLoader::new(CompressedImageFormats::NONE))
            .init_resource::<NosRenderSettings>()
            .init_resource::<PreparedTextures>()
            .init_resource::<TextureFiles>()
            .add_systems(Update, prepare_textures);
        let server = app.world().resource::<AssetServer>().clone();
        let texture = server.load::<Image>("grass.png");
        // How many sizes it has, and if its pixels are sharp up close and smooth
        // far away.
        let mut shown_once = |red: u8| {
            for _ in 0..400 {
                app.update();
                let image = app.world().resource::<Assets<Image>>().get(&texture);
                if image.is_some_and(|i| i.data.as_ref().unwrap()[0] == red) {
                    // What follows the load comes a little later.
                    (0..5).for_each(|_| app.update());
                    let image = app.world().resource::<Assets<Image>>().get(&texture).unwrap();
                    let ImageSampler::Descriptor(sampler) = &image.sampler else { panic!("not prepared") };
                    let nearest = [sampler.mag_filter, sampler.min_filter].map(|f| matches!(f, ImageFilterMode::Nearest));
                    return (image.texture_descriptor.mip_level_count, nearest);
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            panic!("not loaded");
        };
        assert_eq!(shown_once(50), (3, [true, false]));
        write(200);
        server.reload("grass.png");
        assert_eq!(shown_once(200), (3, [true, false]), "loaded again");
        // Tools are told it was prepared twice, and how big its file is.
        let file = app.world().resource::<TextureFiles>().of(&texture).unwrap();
        assert_eq!((file.as_read, file.prepared), (UVec2::splat(4), 2));

        // Loaded twice within two frames, both events come at once; and for one
        // that's prepared already they change nothing.
        let fresh = || Image::new_fill(SMALL, TextureDimension::D2, &[90, 0, 0, 255], FORMAT, RenderAssetUsages::default());
        for (image, why) in [(Some(fresh()), "both at once"), (None, "prepared already")] {
            if let Some(image) = image {
                app.world_mut().resource_mut::<Assets<Image>>().insert(&texture, image);
            }
            let id = texture.id();
            app.world_mut().send_event(AssetEvent::Added { id });
            app.world_mut().send_event(AssetEvent::LoadedWithDependencies { id });
            app.update();
            let image = app.world().resource::<Assets<Image>>().get(&texture).unwrap();
            let ImageSampler::Descriptor(sampler) = &image.sampler else { panic!("not prepared") };
            assert_eq!(image.texture_descriptor.mip_level_count, 3, "{why}");
            assert!(matches!(sampler.min_filter, ImageFilterMode::Linear), "{why}");
        }
        let _ = std::fs::remove_dir_all(folder);
    }
}
