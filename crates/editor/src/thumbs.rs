//! Pictures of assets for the Content Browser.
//!
//! Models, prefabs and materials (on a ball) are photographed by a small camera in a
//! studio far above the level, one at a time and only once someone looks at them.

use std::collections::HashMap;

use bevy::{
    asset::RenderAssetUsages,
    core_pipeline::tonemapping::Tonemapping,
    prelude::*,
    render::{
        camera::RenderTarget,
        mesh::MeshTag,
        primitives::Aabb,
        render_resource::{Extent3d, TextureDimension, TextureFormat, TextureUsages},
    },
    tasks::{block_on, poll_once, AsyncComputeTaskPool, Task},
};
use bevy_egui::{egui, EguiContexts};
use nos_engine::{
    level::spawn_object,
    material::{MaterialAsset, MaterialFiles, MaterialKind},
    object_light::ObjectLight,
    prelude::*,
    render::{post_process_volume::IgnorePostProcessVolumes, wind::Sways},
    sound::{is_sound_file, SoundFile},
};

use crate::{
    content::{kind_of, sounds_in, ContentKind},
    outliner::look_of,
    theme::{self, icons},
    ui::{assets_root, EditorHidden},
};

pub struct ThumbnailPlugin;

impl Plugin for ThumbnailPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Thumbnails>().add_systems(
            Update,
            (start, frame_and_shoot).chain().run_if(in_state(EngineMode::Editing)),
        );
    }
}

const STUDIO: Vec3 = Vec3::new(0.0, 3000.0, 0.0);
const PIXELS: u32 = 192;
/// Frames for the picture to be drawn in.
const EXPOSURE: u32 = 4;
const GIVE_UP: u32 = 900;

#[derive(Clone, Debug)]
pub enum Picture {
    /// With its width divided by its height.
    Image(egui::TextureId, f32),
    /// Loudness over time, and seconds.
    Wave(Vec<f32>, f32),
    Icon(&'static str, egui::Color32),
}

enum Thumb {
    Waiting,
    /// Ready, and width divided by height once that's known.
    Image(Handle<Image>, egui::TextureId),
    Sound(Handle<SoundFile>),
    /// Its wave being made.
    Listening(Task<(Vec<f32>, f32)>),
    Wave(Vec<f32>, f32),
    Icon(&'static str, egui::Color32),
}

#[derive(Resource, Default)]
pub struct Thumbnails {
    made: HashMap<String, Thumb>,
    shooting: Option<Shoot>,
    /// Material files being read for their pictures.
    reading: HashMap<String, Handle<MaterialAsset>>,
}

struct Shoot {
    path: String,
    root: Entity,
    camera: Entity,
    image: Handle<Image>,
    age: u32,
    framed_at: Option<u32>,
}

impl Thumbnails {
    /// The picture so far; asks for it if there is none.
    pub fn picture(&mut self, path: &str, kind: ContentKind, images: &Assets<Image>) -> Picture {
        match self.made.get(path) {
            Some(Thumb::Image(handle, id)) => {
                let aspect = images.get(handle).map_or(1.0, |i| i.width() as f32 / i.height().max(1) as f32);
                Picture::Image(*id, aspect)
            }
            Some(Thumb::Wave(peaks, seconds)) => Picture::Wave(peaks.clone(), *seconds),
            Some(Thumb::Icon(icon, color)) => Picture::Icon(icon, *color),
            Some(_) => Picture::Icon(kind.icon(), theme::TEXT_DIM),
            None => {
                let photo = matches!(
                    kind,
                    ContentKind::Model | ContentKind::Prefab | ContentKind::Sound | ContentKind::Image | ContentKind::Material
                );
                let thumb = if photo { Thumb::Waiting } else { Thumb::Icon(kind.icon(), kind.color()) };
                self.made.insert(path.to_owned(), thumb);
                Picture::Icon(kind.icon(), kind.color())
            }
        }
    }
}

impl Thumbnails {
    /// The file of the asset `path` is another now, or gone: its picture is made again when
    /// it's next looked at, and those of prefabs, which may have it in them.
    pub fn forget(world: &mut World, path: &str) {
        let Some(mut thumbs) = world.get_resource_mut::<Self>() else { return };
        // (A material's instances look as it does.)
        let stale = |one: &String| one == path || matches!(kind_of(one), ContentKind::Prefab | ContentKind::Material);
        thumbs.reading.retain(|one, _| !stale(one));
        let gone: Vec<Thumb> = thumbs.made.extract_if(|one, _| stale(one)).map(|(_, thumb)| thumb).collect();
        if let Some(shoot) = thumbs.shooting.take_if(|shoot| stale(&shoot.path)) {
            world.despawn(shoot.root);
            world.despawn(shoot.camera);
        }
        let Some(mut textures) = world.get_resource_mut::<bevy_egui::EguiUserTextures>() else { return };
        for thumb in gone {
            if let Thumb::Image(image, _) = thumb {
                textures.remove_image(&image);
            }
        }
    }
}

/// Draws `picture` into `rect` (the dark square of a thumbnail): an image fitted
/// in it, a sound's wave (with its seconds where there's room) or an icon of
/// `icon_size`. The Content Browser's tiles and Details' asset pickers use it.
pub fn paint(painter: &egui::Painter, rect: egui::Rect, picture: &Picture, icon_size: f32) {
    match picture {
        Picture::Image(texture, aspect) => {
            let fit = egui::vec2(aspect.min(1.0), (1.0 / aspect).min(1.0)) * (rect.width() - 2.0);
            let at = egui::Rect::from_center_size(rect.center() - egui::vec2(0.0, 1.0), fit);
            let all = egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0));
            painter.image(*texture, at, all, egui::Color32::WHITE);
        }
        Picture::Wave(peaks, seconds) => {
            let margin = (rect.width() * 0.07).min(6.0);
            let step = (rect.width() - margin * 2.0) / peaks.len().max(1) as f32;
            let loudest = peaks.iter().copied().fold(0.01, f32::max);
            for (i, peak) in peaks.iter().enumerate() {
                let half = (peak / loudest * rect.height() * 0.3).max(0.5);
                let x = rect.left() + margin + (i as f32 + 0.5) * step;
                let y = egui::Rangef::new(rect.center().y - half, rect.center().y + half);
                painter.vline(x, y, egui::Stroke::new((step * 0.6).max(1.0), theme::kind::SOUND));
            }
            if rect.width() >= 64.0 {
                let text = if *seconds < 10.0 { format!("{seconds:.1} s") } else { format!("{seconds:.0} s") };
                let at = rect.right_top() + egui::vec2(-5.0, 4.0);
                let font = egui::FontId::proportional(10.5);
                painter.text(at, egui::Align2::RIGHT_TOP, text, font, theme::TEXT_DIM);
            }
        }
        Picture::Icon(icon, color) => {
            let font = egui::FontId::proportional(icon_size);
            painter.text(rect.center(), egui::Align2::CENTER_CENTER, icon, font, *color);
        }
    }
}

/// Only what can be seen, without doing anything.
fn visible_parts(objects: &[LevelObjectData]) -> Vec<LevelObjectData> {
    objects
        .iter()
        .filter_map(|object| {
            let kind = match &object.kind {
                ObjectKind::Player => ObjectKind::Mannequin,
                ObjectKind::Tv { .. } => ObjectKind::Tv { video: None, camera: None },
                kind @ (ObjectKind::Model { .. } | ObjectKind::Primitive { .. } | ObjectKind::Mannequin) => {
                    kind.clone()
                }
                _ => return None,
            };
            Some(LevelObjectData::new(object.name.clone(), (&object.transform).into(), kind))
        })
        .collect()
}

fn start(world: &mut World) {
    world.resource_scope(|world, mut thumbs: Mut<Thumbnails>| {
        let thumbs = &mut *thumbs;
        // Sounds that have arrived.
        for thumb in thumbs.made.values_mut() {
            if let Thumb::Sound(handle) = thumb {
                if let Some(sound) = world.resource::<Assets<SoundFile>>().get(&*handle) {
                    let sound = sound.clone();
                    // (Unpacking a long one takes a moment.)
                    *thumb = Thumb::Listening(AsyncComputeTaskPool::get().spawn(async move { (sound.peaks(40), sound.seconds()) }));
                }
            }
            if let Thumb::Listening(task) = thumb {
                if let Some((peaks, seconds)) = block_on(poll_once(task)) {
                    *thumb = Thumb::Wave(peaks, seconds);
                }
            }
        }
        let waiting = thumbs.made.iter().filter(|(_, t)| matches!(t, Thumb::Waiting));
        // In the order they're shown in, not at random.
        let Some(path) = waiting.map(|(path, _)| path.clone()).min() else { return };
        let server = world.resource::<AssetServer>().clone();
        let sound = |path: String| Thumb::Sound(server.load(path));
        let thumb = match kind_of(&path) {
            ContentKind::Image => {
                let handle: Handle<Image> = server.load(path.clone());
                let mut textures = world.resource_mut::<bevy_egui::EguiUserTextures>();
                Thumb::Image(handle.clone(), textures.add_image(handle))
            }
            ContentKind::Sound => sound(path.clone()),
            _ if thumbs.shooting.is_some() => return,
            ContentKind::Material => {
                let file = thumbs.reading.entry(path.clone()).or_insert_with(|| server.load(path.clone())).clone();
                let Some(surface) = material_surface(world, &path, &file) else { return };
                thumbs.reading.remove(&path);
                match surface {
                    Ok(surface) => {
                        thumbs.shooting = Some(set_up_ball(world, path, surface));
                        return;
                    }
                    Err(thumb) => thumb,
                }
            }
            kind => {
                let objects = if kind == ContentKind::Prefab {
                    Prefab::load(&assets_root().join(&path)).map(|p| p.objects).unwrap_or_default()
                } else {
                    let model = ObjectKind::Model { path: path.clone(), animated: false, autoplay: None };
                    vec![LevelObjectData::new("Model", Transform::IDENTITY, model)]
                };
                let parts = visible_parts(&objects);
                let placed_sound = objects.iter().find_map(|o| match &o.kind {
                    ObjectKind::Sound(s) if !s.sound.is_empty() => Some(s.sound.clone()),
                    _ => None,
                });
                if !parts.is_empty() {
                    thumbs.shooting = Some(set_up(world, path, &parts));
                    return;
                }
                let file = placed_sound.and_then(|s| {
                    if is_sound_file(&s) { Some(s) } else { sounds_in(&assets_root(), &s) }
                });
                match (file, objects.first()) {
                    (Some(file), _) => sound(file),
                    (None, Some(object)) => {
                        let (icon, mut color) = look_of(&object.kind, object.actor.is_some());
                        if let ObjectKind::PointLight { color: c, .. } | ObjectKind::SpotLight { color: c, .. } =
                            &object.kind
                        {
                            let [r, g, b] = c.map(|c| (c.clamp(0.0, 1.0) * 255.0) as u8);
                            color = egui::Color32::from_rgb(r, g, b);
                        }
                        Thumb::Icon(icon, color)
                    }
                    (None, None) => Thumb::Icon(icons::WARNING, theme::STOP),
                }
            }
        };
        thumbs.made.insert(path, thumb);
    });
}

/// What the material file `file` (at `path`) is drawn with, once it and its parents are
/// read; a screen effect's icon (it has no surface), or a warning for a file that can't be
/// read.
fn material_surface(world: &mut World, path: &str, file: &Handle<MaterialAsset>) -> Option<Result<NosMaterial, Thumb>> {
    let server = world.resource::<AssetServer>().clone();
    if matches!(server.get_load_state(file), Some(bevy::asset::LoadState::Failed(_))) {
        return Some(Err(Thumb::Icon(icons::WARNING, theme::STOP)));
    }
    let read = world.get_resource::<Assets<MaterialAsset>>()?.get(file)?.clone();
    // A screen effect or a widget's isn't drawn on objects: its icon, as an instance of one.
    let kind = match read.is_instance() {
        true => crate::content::material_kind(&assets_root(), path).unwrap_or_default(),
        false => read.kind,
    };
    if kind != MaterialKind::Surface {
        return Some(Err(Thumb::Icon(ContentKind::Material.icon(), ContentKind::Material.color())));
    }
    world.resource_scope(|world, mut files: Mut<MaterialFiles>| {
        world.resource_scope(|world, files_read: Mut<Assets<MaterialAsset>>| {
            let mut images = world.resource_mut::<Assets<Image>>();
            files.surface_of(&read, path, &files_read, &server, &mut images).map(|(surface, ..)| Ok(surface))
        })
    })
}

/// A ball showing `surface` (a material's), in the studio, and its camera.
fn set_up_ball(world: &mut World, path: String, surface: NosMaterial) -> Shoot {
    let root = world.spawn((Name::new("Thumbnail"), Transform::from_translation(STUDIO), Visibility::default(), EditorHidden)).id();
    let mesh = world.resource_mut::<Assets<Mesh>>().add(Sphere::new(0.5).mesh().uv(32, 16));
    let material = world.resource_mut::<Assets<NosMaterial>>().add(surface);
    world.spawn((Mesh3d(mesh), MeshMaterial3d(material), Transform::default(), EditorHidden, ChildOf(root)));
    let (image, camera) = studio_camera(world);
    Shoot { path, root, camera, image, age: 0, framed_at: None }
}

fn set_up(world: &mut World, path: String, parts: &[LevelObjectData]) -> Shoot {
    // Seen from the front, whichever way it faced in its level.
    let turned = parts.first().map_or(0.0, |part| {
        Transform::from(&part.transform).rotation.to_euler(EulerRot::YXZ).0
    });
    let root = world
        .spawn((
            Name::new("Thumbnail"),
            Transform::from_translation(STUDIO).with_rotation(Quat::from_rotation_y(-turned)),
            Visibility::default(),
            EditorHidden,
        ))
        .id();
    for part in parts {
        let object = spawn_object(world, part);
        // Not part of the level.
        world.entity_mut(object).remove::<(LevelObject, ListOrder)>().insert(ChildOf(root));
    }

    let (image, camera) = studio_camera(world);
    Shoot { path, root, camera, image, age: 0, framed_at: None }
}

/// The studio's camera, off until what it shows is framed, and the picture it draws into.
fn studio_camera(world: &mut World) -> (Handle<Image>, Entity) {
    let size = Extent3d { width: PIXELS, height: PIXELS, depth_or_array_layers: 1 };
    let mut image = Image::new_fill(
        size,
        TextureDimension::D2,
        &[0, 0, 0, 255],
        TextureFormat::Bgra8UnormSrgb,
        RenderAssetUsages::default(),
    );
    image.texture_descriptor.usage =
        TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST | TextureUsages::RENDER_ATTACHMENT;
    let image = world.resource_mut::<Assets<Image>>().add(image);
    let camera = world
        .spawn((
            Name::new("Thumbnail Camera"),
            EditorHidden,
            // A picture of the asset alone, as Unreal's thumbnails.
            IgnorePostProcessVolumes,
            Camera3d::default(),
            Camera {
                target: RenderTarget::Image(image.clone().into()),
                clear_color: ClearColorConfig::Custom(theme::bevy_colour(theme::BG_THUMB)),
                is_active: false,
                order: -10,
                ..default()
            },
            Projection::from(PerspectiveProjection { fov: 0.5, near: 0.05, far: 20.0, ..default() }),
            Msaa::Off,
            Tonemapping::None,
            Transform::from_translation(STUDIO + Vec3::new(1.5, 1.25, 2.6) * 0.65)
                .looking_at(STUDIO, Vec3::Y),
        ))
        .id();
    (image, camera)
}

/// The box around all meshes in `root` at rest, or `None` while something is loading.
fn bounds(
    root: Entity,
    children: &Query<&Children>,
    meshes: &Query<(Option<&Aabb>, &GlobalTransform, Option<&MeshMaterial3d<NosMaterial>>, Option<&Sways>), With<Mesh3d>>,
    scenes: &Query<(), With<SceneRoot>>,
    materials: &Assets<NosMaterial>,
    server: &AssetServer,
) -> Option<(Vec3, Vec3)> {
    let (mut min, mut max) = (Vec3::INFINITY, Vec3::NEG_INFINITY);
    for entity in children.iter_descendants(root) {
        if scenes.contains(entity) && children.get(entity).is_err() {
            return None;
        }
        let Ok((aabb, at, material, sways)) = meshes.get(entity) else { continue };
        // Every texture it reads (a material of blocks reads up to three).
        let material = materials.get(&material?.0)?;
        let textures = [&material.texture, &material.normal_map, &material.metallic_roughness_map];
        if textures.into_iter().flatten().any(|t| server.get_load_state(t).is_some_and(|s| s.is_loading())) {
            return None;
        }
        // Without the room it has to sway.
        let aabb = Sways::at_rest(sways, aabb?);
        for corner in 0..8 {
            let side = |bit: i32| if corner & bit == 0 { -1.0 } else { 1.0 };
            let offset = Vec3::new(side(1), side(2), side(4)) * Vec3::from(aabb.half_extents);
            let point = at.transform_point(Vec3::from(aabb.center) + offset);
            (min, max) = (min.min(point), max.max(point));
        }
    }
    min.is_finite().then_some((min, max))
}

#[allow(clippy::too_many_arguments)]
fn frame_and_shoot(
    mut commands: Commands,
    mut thumbs: ResMut<Thumbnails>,
    mut contexts: EguiContexts,
    mut cameras: Query<&mut Camera>,
    mut transforms: Query<&mut Transform>,
    children: Query<&Children>,
    meshes: Query<(Option<&Aabb>, &GlobalTransform, Option<&MeshMaterial3d<NosMaterial>>, Option<&Sways>), With<Mesh3d>>,
    scenes: Query<(), With<SceneRoot>>,
    materials: Res<Assets<NosMaterial>>,
    server: Res<AssetServer>,
) {
    let Some(shoot) = &mut thumbs.shooting else { return };
    shoot.age += 1;
    let done = match shoot.framed_at {
        Some(at) => shoot.age > at + EXPOSURE,
        None => {
            let found = bounds(shoot.root, &children, &meshes, &scenes, &materials, &server);
            if let (Some((min, max)), Ok(mut root)) = (found, transforms.get_mut(shoot.root)) {
                // Everything the same size: one metre from corner to corner.
                let scale = 1.0 / (max - min).length().max(1e-4);
                root.scale = Vec3::splat(scale);
                root.translation = STUDIO - ((min + max) / 2.0 - STUDIO) * scale;
                let light = ObjectLight {
                    color: Vec3::splat(1.25),
                    direction: Vec3::new(-0.35, 0.75, 0.55).normalize() * 0.75,
                };
                for part in children.iter_descendants(shoot.root).filter(|e| meshes.contains(*e)) {
                    commands.entity(part).insert((MeshTag(light.pack()), EditorHidden));
                }
                if let Ok(mut camera) = cameras.get_mut(shoot.camera) {
                    camera.is_active = true;
                }
                shoot.framed_at = Some(shoot.age);
            }
            false
        }
    };
    if !done && shoot.age < GIVE_UP {
        return;
    }
    let Some(shoot) = thumbs.shooting.take() else { return };
    commands.entity(shoot.root).despawn();
    commands.entity(shoot.camera).despawn();
    let thumb = match shoot.framed_at {
        Some(_) => Thumb::Image(shoot.image.clone(), contexts.add_image(shoot.image)),
        None => Thumb::Icon(icons::WARNING, theme::STOP),
    };
    thumbs.made.insert(shoot.path, thumb);
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::ecs::system::RunSystemOnce;
    use nos_engine::{bake::BakeCountdown, look::LookPlugin, render::wind::WindPlugin, testing::{solid, test_app_with}};

    /// What sways has room for it in its bounds: the picture is of the thing itself.
    #[test]
    fn a_thing_that_sways_isnt_framed_smaller() {
        let mut app = test_app_with(60.0, LookPlugin);
        app.init_asset::<Shader>().init_asset::<bevy::render::storage::ShaderStorageBuffer>();
        WindPlugin.build(&mut app);
        app.init_resource::<BakeCountdown>();
        let framed = |app: &mut App, sway: Sway| {
            let mut post = solid(Shape::Cuboid { size: [0.2, 3.0, 0.2] }, Transform::from_xyz(0.0, 1.5, 0.0));
            post.look.sway = sway;
            let post = spawn_object(app.world_mut(), &post);
            let root = app.world_mut().spawn((Transform::default(), Visibility::default())).add_child(post).id();
            (0..4).for_each(|_| app.update());
            let grown = app.world().get::<Aabb>(post).unwrap().half_extents.x;
            let run = move |children: Query<&Children>,
                            meshes: Query<(Option<&Aabb>, &GlobalTransform, Option<&MeshMaterial3d<NosMaterial>>, Option<&Sways>), With<Mesh3d>>,
                            scenes: Query<(), With<SceneRoot>>,
                            materials: Res<Assets<NosMaterial>>,
                            server: Res<AssetServer>| bounds(root, &children, &meshes, &scenes, &materials, &server);
            (app.world_mut().run_system_once(run).unwrap().expect("loaded"), grown)
        };
        let (still, narrow) = framed(&mut app, default());
        let (swaying, grown) = framed(&mut app, Sway { distance: 0.5, ..default() });
        assert!(grown > narrow + 0.3, "it has room to sway: {grown}");
        assert_eq!(swaying, still);
    }
}
