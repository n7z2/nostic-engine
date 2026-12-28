//! Levels: save / load the editable world as a RON file.
//!
//! A [`Level`] is a list of [`LevelObjectData`]. Each object describes how to
//! *rebuild* itself (a glTF model, a primitive, a light, a TV, the player...)
//! rather than storing meshes, so procedurally generated content round-trips.
//! Every spawned root carries a [`LevelObject`] component recording its kind;
//! saving reads that plus the live Transform / light / flag components.
//!
//! Files live in `assets/levels/*.level.ron`. Drive it with [`LevelCommand`]
//! events; [`CurrentLevel`] tracks the open file.
//!
//! Only root objects, and those attached to another in the level ([`LevelAttach`]), are
//! saved: edits to a model's children are not kept.

use std::path::{Path, PathBuf};

use bevy::{
    asset::RenderAssetUsages,
    prelude::*,
    render::mesh::{Indices, PrimitiveTopology, VertexAttributeValues},
};
use serde::{Deserialize, Serialize};

use crate::{
    actor::{game_classes::GameClasses, sky::BeforeGame, ActorData, ActorRegistry, Attached, Perception},
    cctv::{CameraFeed, SecurityCamera},
    character::Character,
    collision::{CollisionFilter, ObjectCollision, ObjectRole},
    copies::{CopyChoices, CopySettings, HideBeyond},
    anim::{states::ModelStates, AnimatedModel},
    asset_root,
    bake::{clear_static, BakeCountdown, LightingBuild, StaticGeometry},
    look::{Look, MadeOf},
    material::MaterialSlots,
    nav::{AffectsNoNavigation, NavigationLink},
    particles::Particles,
    render::{picture::PictureSettings, post_process_volume::PostProcessVolume, sky::{Clouds, Sky}, wind::Wind, world_light::{NosAmbientLight, NosDirectionalLight, NosHeightFog}},
    demo::{checker_image, DemoFlicker, DemoOrbit},
    physics::{own_parts, CollisionReady, PhysicsProp},
    player::PlayerController,
    project::ProjectSettings,
    render::{lighting::{CastsNoShadow, LightingMethod}, LightGroups, LightMobility, NosEnvironment, NosMaterial, NosPointLight, clamp_bounce, clamp_bulb_size, clamp_fade_curve, clamp_fog_glow, clamp_shadow_offset, clamp_shadow_offset_on_slopes, clamp_shine, clamp_warmth, FADE_CURVE, SHADOW_OFFSET, SHADOW_OFFSET_ON_SLOPES, SPOT_SHADOW_OFFSET, SPOT_SHADOW_OFFSET_ON_SLOPES, WHITE_WARMTH},
    shadows::BlobShadow,
    sound::{Footsteps, zone::SoundZone, SoundSource},
    world_rules::{RulesBeforePlay, WorldRules},
    standalone::{put_player_at_start, StartAt},
    video::{VideoScreen, VideoSource},
    volume::CollisionVolume,
    widget::PlacedWidget,
    EngineMode,
};

pub mod checks;
pub mod components;
pub mod opening;

pub use components::{ObjectComponent, ObjectComponentData, ObjectComponents};

pub const LEVEL_EXTENSION: &str = "level.ron";
/// `texture` value for the built-in checker pattern.
pub const BUILTIN_CHECKER: &str = "builtin:checker";

pub struct LevelPlugin;

impl Plugin for LevelPlugin {
    fn build(&self, app: &mut App) {
        app.add_event::<LevelCommand>()
            .init_resource::<CurrentLevel>()
            .init_resource::<checks::LevelProblems>()
            .add_systems(PreUpdate, (handle_level_commands.in_set(LevelCommandSet), put_player_at_start.run_if(resource_exists::<StartAt>)).chain())
            .add_systems(Update, (show_or_hide, checks::keep_reported_problems));
    }
}

/// Where the [`LevelCommand`]s asked for so far are done, in `PreUpdate`.
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct LevelCommandSet;

// ---------------------------------------------------------------------------
// File format
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Level {
    pub name: String,
    #[serde(default)]
    pub environment: EnvironmentData,
    /// Level Settings > World: its gravity, kill height and time scale; written
    /// only when it has any of its own.
    #[serde(default, skip_serializing_if = "WorldRules::is_default")]
    pub world: WorldRules,
    /// Level Settings > Game: the classes its game runs with, where it has its
    /// own (else the project's); written only when it has any.
    #[serde(default, skip_serializing_if = "GameClasses::is_default")]
    pub game: GameClasses,
    /// Folders in the editor's list, so empty ones are kept. "A/B" is B in A.
    #[serde(default)]
    pub folders: Vec<String>,
    pub objects: Vec<LevelObjectData>,
}

impl Level {
    pub fn empty(name: &str) -> Self {
        let mut objects = default_world_light();
        objects.push(LevelObjectData::new(
                "Ground",
                Transform::IDENTITY,
                ObjectKind::Primitive {
                    shape: Shape::Plane {
                        size: [40.0, 40.0],
                        subdivisions: 59,
                    },
                    color: [1.0; 4],
                    texture: Some(BUILTIN_CHECKER.into()),
                    vertex_color_is_lighting: true,
                    glow: false,
                    glow_brightness: 1.0,
                },
            )
            .with_static());
        Self { name: name.into(), environment: EnvironmentData::default(), world: WorldRules::default(), game: GameClasses::default(), folders: Vec::new(), objects }
    }

    /// Reads a level file. One saved before the level's sun, ambient light, fog
    /// and picture were objects has them made into objects, first in its list
    /// ([`Self::move_old_settings_into_objects`]).
    pub fn load(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        Self::from_ron(&text).map_err(|e| format!("{}: {e}", path.display()))
    }

    /// [`Level::load`] from a level file's text. Its World values are kept
    /// within what they can be ([`WorldRules::cleaned`]): a file written by
    /// hand can say anything.
    pub fn from_ron(text: &str) -> Result<Self, String> {
        let mut level: Level = ron::from_str(text).map_err(|e| e.to_string())?;
        level.world = level.world.cleaned();
        level.move_old_settings_into_objects();
        Ok(level)
    }

    /// An older file's Level Settings that are objects now, made into them,
    /// first in its list: its sun, ambient light and fog
    /// ([`EnvironmentData::old_world_light`]), then its picture as an Effect
    /// Volume set to Everywhere ([`EnvironmentData::old_picture`]), under every
    /// other volume (as the level's settings were under them all), so it looks
    /// as it did. Nothing for a file saved since.
    pub fn move_old_settings_into_objects(&mut self) {
        let mut first = self.environment.old_world_light();
        if let Some(mut volume) = self.environment.old_picture() {
            let volumes = self.objects.iter().filter_map(|object| match &object.kind {
                ObjectKind::PostProcessVolume(volume) => Some(volume.priority),
                _ => None,
            });
            volume.priority = volumes.fold(0.0, f32::min);
            let place = Transform::from_xyz(0.0, volume.size[1] / 2.0, 0.0);
            first.push(LevelObjectData::new("Effect Volume", place, ObjectKind::PostProcessVolume(volume)));
        }
        self.objects.splice(0..0, first);
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        let config = ron::ser::PrettyConfig::default().struct_names(false);
        let text = ron::ser::to_string_pretty(self, config).map_err(|e| e.to_string())?;
        write_safely(path, &text)
    }
}

/// Writes a file next to it first, so that a crash halfway doesn't leave half a
/// level. If it can't be written, `path` is as it was. Text or bytes.
pub fn write_safely(path: &Path, text: impl AsRef<[u8]>) -> Result<(), String> {
    let error = |e: std::io::Error| format!("{}: {e}", path.display());
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(error)?;
    }
    let mut new = path.as_os_str().to_owned();
    new.push(".new");
    let written = std::fs::write(&new, text).and_then(|()| std::fs::rename(&new, path));
    if written.is_err() {
        let _ = std::fs::remove_file(&new);
    }
    written.map_err(error)
}

/// Level Settings, as a level file has them. Its sun, ambient light and fog are
/// objects ([`crate::render::world_light`]), its picture Effect Volumes
/// ([`crate::render::post_process_volume`]): files from before have them here,
/// read and made into those objects as the level loads ([`Self::old_world_light`],
/// [`Self::old_picture`]), never written.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EnvironmentData {
    // An older file's sun, ambient light and fog.
    #[serde(default, deserialize_with = "some", skip_serializing)]
    pub ambient_color: Option<[f32; 3]>,
    #[serde(default, deserialize_with = "some", skip_serializing)]
    pub ambient_intensity: Option<f32>,
    #[serde(default, deserialize_with = "some", skip_serializing)]
    pub sun_direction: Option<[f32; 3]>,
    #[serde(default, deserialize_with = "some", skip_serializing)]
    pub sun_color: Option<[f32; 3]>,
    #[serde(default, deserialize_with = "some", skip_serializing)]
    pub sun_intensity: Option<f32>,
    #[serde(default, deserialize_with = "some", skip_serializing)]
    pub sun_shadows: Option<bool>,
    #[serde(default, deserialize_with = "some", skip_serializing)]
    pub sun_fog_glow: Option<f32>,
    #[serde(default, deserialize_with = "some", skip_serializing)]
    pub fog_enabled: Option<bool>,
    #[serde(default, deserialize_with = "some", skip_serializing)]
    pub fog_color: Option<[f32; 3]>,
    #[serde(default, deserialize_with = "some", skip_serializing)]
    pub fog_start: Option<f32>,
    #[serde(default, deserialize_with = "some", skip_serializing)]
    pub fog_end: Option<f32>,
    // An older file's picture: its colour levels, dither, exposure, tone
    // mapping, bloom, ambient occlusion and volumetric fog, now an Effect
    // Volume's ([`Self::old_picture`]).
    #[serde(default, deserialize_with = "some", skip_serializing)]
    pub color_levels: Option<f32>,
    #[serde(default, deserialize_with = "some", skip_serializing)]
    pub dither: Option<bool>,
    #[serde(default, skip_serializing)]
    pub picture: PictureSettings,
    /// The level's own Lighting Method; none (and in older files) follows the
    /// project's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lighting_method: Option<LightingMethod>,
    /// What things sway in; the engine's own in older files, written only when
    /// it's another.
    #[serde(default, skip_serializing_if = "Wind::is_default")]
    pub wind: Wind,
    // Older files may still have `screen_widgets` (widget files over the
    // player's view, before roadmap item 16 part 5): skipped.
}

/// An older file's setting that's there, as it was written (without `Some`).
fn some<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(read: D) -> Result<Option<T>, D::Error> {
    T::deserialize(read).map(Some)
}

impl EnvironmentData {
    /// Puts these Level Settings into `env`, keeping the sun, ambient light and
    /// fog its objects give it and the colour levels and dither its Effect
    /// Volumes give it: an undo of a change to Level Settings.
    pub fn put_into(&self, env: &mut NosEnvironment) {
        let own = NosEnvironment::from(self);
        let kept = env.clone();
        *env = NosEnvironment { lighting_method: own.lighting_method, wind: own.wind, ..kept };
    }

    /// An older file's sun, ambient light and fog as the objects that give them
    /// now, taken out of it: a Directional Light if its sun shone, an Ambient
    /// Light if there was ambient light, a Height Fog if its fog was on (as
    /// thick at every height, as it was), or at Strength 0 if it was off with a
    /// colour (the background and the sky's haze). None from a file saved since.
    pub fn old_world_light(&mut self) -> Vec<LevelObjectData> {
        let picture = (self.color_levels, self.dither, self.picture);
        let old = std::mem::replace(self, Self { lighting_method: self.lighting_method, wind: self.wind, ..Self::from(&NosEnvironment::default()) });
        (self.color_levels, self.dither, self.picture) = picture;
        let mut objects = Vec::new();
        let (sun, ambient, fog) = (NosDirectionalLight::default(), NosAmbientLight::default(), NosHeightFog::default());
        if old.sun_intensity.is_some_and(|i| i > 0.0) {
            let light = NosDirectionalLight {
                color: old.sun_color.unwrap_or(sun.color),
                intensity: old.sun_intensity.unwrap_or(sun.intensity),
                shadows: old.sun_shadows.unwrap_or(true),
                fog_glow: old.sun_fog_glow.unwrap_or(1.0),
                ..sun
            };
            let along = old.sun_direction.map(Vec3::from_array).unwrap_or(NosEnvironment::default().sun_direction);
            objects.push(LevelObjectData::new("Directional Light", sun_placed(along), ObjectKind::DirectionalLight(light)));
        }
        if old.ambient_intensity.is_some_and(|i| i > 0.0) {
            let light = NosAmbientLight { color: old.ambient_color.unwrap_or(ambient.color), intensity: old.ambient_intensity.unwrap_or(ambient.intensity) };
            objects.push(LevelObjectData::new("Ambient Light", Transform::from_xyz(1.0, 4.0, 0.0), ObjectKind::AmbientLight(light)));
        }
        // Its fog's colour was the background where there's no sky and what a Sky's
        // haze fades to, with the fog off too: kept by a fog that hides nothing.
        let background = old.fog_color.filter(|c| *c != [0.0; 3]);
        if old.fog_enabled == Some(true) || background.is_some() {
            let (start, end) = (old.fog_start.unwrap_or(fog.start), old.fog_end.unwrap_or(fog.end));
            let strength = if old.fog_enabled == Some(true) { 1.0 } else { 0.0 };
            let fog = NosHeightFog { color: old.fog_color.unwrap_or(fog.color), start, end, strength, ..fog };
            objects.push(LevelObjectData::new("Height Fog", Transform::IDENTITY, ObjectKind::HeightFog(fog)));
        }
        objects
    }

    /// An older file's picture (its colour levels, dither and the rest) as the
    /// Effect Volume set to Everywhere that gives it now, taken out of it: none
    /// if it was the engine's own, or from a file saved since. Unreal 5 has the
    /// look in post-process volumes, not World Settings.
    pub fn old_picture(&mut self) -> Option<PostProcessVolume> {
        let usual = NosEnvironment::default();
        let mut picture = std::mem::take(&mut self.picture);
        let levels = self.color_levels.take().or(picture.color_levels).map(crate::project::clamp_color_levels);
        picture.color_levels = levels.filter(|levels| *levels != usual.color_levels);
        picture.dither = self.dither.take().or(picture.dither).filter(|dither| *dither != usual.dither);
        (!picture.is_empty()).then(|| PostProcessVolume { unbound: true, picture, ..default() })
    }
}

/// A Directional Light above the middle of the level, shining `along`.
fn sun_placed(along: Vec3) -> Transform {
    let along = along.try_normalize().unwrap_or(Vec3::NEG_Y);
    // Turned and tilted only, never rolled, as one turns it by hand.
    let (turn, tilt) = (f32::atan2(-along.x, -along.z), along.y.clamp(-1.0, 1.0).asin());
    Transform::from_xyz(0.0, 4.0, 0.0).with_rotation(Quat::from_euler(EulerRot::YXZ, turn, tilt, 0.0))
}

/// What lights a new level: the engine's own sun, ambient light and fog, as
/// Unreal's new levels have a Directional Light, Sky Light and Exponential
/// Height Fog.
pub fn default_world_light() -> Vec<LevelObjectData> {
    vec![
        LevelObjectData::new("Directional Light", sun_placed(NosEnvironment::default().sun_direction), ObjectKind::DirectionalLight(default())),
        LevelObjectData::new("Ambient Light", Transform::from_xyz(1.0, 4.0, 0.0), ObjectKind::AmbientLight(default())),
        LevelObjectData::new("Height Fog", Transform::IDENTITY, ObjectKind::HeightFog(default())),
    ]
}

fn srgb3(c: Color) -> [f32; 3] {
    let s = c.to_srgba();
    [s.red, s.green, s.blue]
}

fn from_srgb3(c: [f32; 3]) -> Color {
    Color::srgb(c[0], c[1], c[2])
}

impl From<&NosEnvironment> for EnvironmentData {
    /// Level Settings: the sun, ambient light and fog are the objects', the
    /// picture the Effect Volumes'.
    fn from(e: &NosEnvironment) -> Self {
        Self {
            ambient_color: None,
            ambient_intensity: None,
            sun_direction: None,
            sun_color: None,
            sun_intensity: None,
            sun_shadows: None,
            sun_fog_glow: None,
            fog_enabled: None,
            fog_color: None,
            fog_start: None,
            fog_end: None,
            color_levels: None,
            dither: None,
            picture: PictureSettings::default(),
            lighting_method: e.lighting_method,
            wind: e.wind,
        }
    }
}

impl From<&EnvironmentData> for NosEnvironment {
    /// Without a sun, ambient light or fog until its objects give them
    /// ([`crate::render::world_light`]), unless it still has an older file's;
    /// in the engine's colour levels and dither until an Effect Volume set to
    /// Everywhere gives others, unless it still has an older file's.
    fn from(d: &EnvironmentData) -> Self {
        let usual = NosEnvironment::default();
        Self {
            ambient_color: d.ambient_color.map_or(usual.ambient_color, from_srgb3),
            ambient_intensity: d.ambient_intensity.unwrap_or(0.0),
            sun_direction: d.sun_direction.map_or(usual.sun_direction, Vec3::from_array),
            sun_color: d.sun_color.map_or(usual.sun_color, from_srgb3),
            sun_intensity: d.sun_intensity.unwrap_or(0.0),
            sun_shadows: d.sun_shadows.unwrap_or(true),
            sun_fog_glow: clamp_fog_glow(d.sun_fog_glow.unwrap_or(1.0)),
            sun_mobility: LightMobility::Dynamic,
            fog_enabled: d.fog_enabled.unwrap_or(false),
            fog_color: d.fog_color.map_or(Color::BLACK, from_srgb3),
            fog_start: d.fog_start.unwrap_or(usual.fog_start),
            fog_end: d.fog_end.unwrap_or(usual.fog_end),
            fog_height: 0.0,
            fog_thinning: 0.0,
            fog_strength: 1.0,
            fog_colour_from_sky: false,
            color_levels: d.color_levels.map_or(usual.color_levels, crate::project::clamp_color_levels),
            dither: d.dither.unwrap_or(usual.dither),
            lighting_method: d.lighting_method,
            wind: d.wind,
        }
    }
}

impl Default for EnvironmentData {
    fn default() -> Self {
        (&NosEnvironment::default()).into()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct TransformData {
    pub translation: [f32; 3],
    pub rotation: [f32; 4],
    pub scale: [f32; 3],
}

impl From<&Transform> for TransformData {
    fn from(t: &Transform) -> Self {
        Self {
            translation: t.translation.to_array(),
            rotation: t.rotation.to_array(),
            scale: t.scale.to_array(),
        }
    }
}

impl From<&TransformData> for Transform {
    fn from(t: &TransformData) -> Self {
        Transform {
            translation: Vec3::from_array(t.translation),
            rotation: saved_rotation(t.rotation),
            scale: Vec3::from_array(t.scale),
        }
    }
}

/// A rotation as a file has it: kept as written when it's already of unit length as
/// far as Bevy is concerned ([`Quat::is_normalized`]), else made so. Normalizing one
/// that already is moves its last digits (a file's `0.70711`, normalized, reads back
/// as `0.70710677`, normalized again as `0.7071068`), so an object read, saved and
/// read again would be another each time.
fn saved_rotation(rotation: [f32; 4]) -> Quat {
    let rotation = Quat::from_array(rotation);
    if rotation.is_normalized() {
        rotation
    } else {
        rotation.normalize()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Shape {
    Cuboid { size: [f32; 3] },
    Plane { size: [f32; 2], subdivisions: u32 },
    Sphere { radius: f32 },
    Capsule { radius: f32, length: f32 },
    Cylinder { radius: f32, height: f32 },
    Cone { radius: f32, height: f32 },
    /// Goes up towards -Z.
    Ramp { size: [f32; 3] },
    /// Go up towards -Z.
    Stairs { size: [f32; 3], steps: u32 },
    /// Lies flat.
    Torus { radius: f32, thickness: f32 },
    /// Open at both ends.
    Pipe { radius: f32, thickness: f32, height: f32 },
    /// A wall with a door or window in the middle: `hole` is its width and
    /// height, `sill` how far up it starts.
    WallWithHole { size: [f32; 3], hole: [f32; 2], sill: f32 },
}

impl Shape {
    pub fn mesh(&self) -> Mesh {
        match *self {
            Shape::Cuboid { size } => box_mesh(size.into()),
            Shape::Plane { size, subdivisions } => Plane3d::default()
                .mesh()
                .size(size[0], size[1])
                .subdivisions(subdivisions)
                .into(),
            Shape::Sphere { radius } => Sphere::new(radius).mesh().uv(24, 16),
            Shape::Capsule { radius, length } => Capsule3d::new(radius, length).into(),
            Shape::Cylinder { radius, height } => {
                Cylinder::new(radius, height).mesh().resolution(16).into()
            }
            Shape::Cone { radius, height } => Cone { radius, height }.mesh().resolution(16).into(),
            Shape::Ramp { size } => ramp_mesh(size.into()),
            Shape::Stairs { size, steps } => stairs_mesh(size.into(), steps.clamp(1, 64)),
            Shape::Torus { radius, thickness } => Torus {
                minor_radius: thickness / 2.0,
                major_radius: radius,
            }
            .mesh()
            .minor_resolution(10)
            .major_resolution(24)
            .into(),
            Shape::Pipe { radius, thickness, height } => pipe_mesh(radius, thickness, height),
            Shape::WallWithHole { size, hole, sill } => wall_mesh(size.into(), hole.into(), sill),
        }
    }
}

/// Largest gap between the points of a box, in metres. Lighting is worked out
/// at the points, so walls need plenty of them.
const BOX_CELL: f32 = 0.2;

/// A box with a grid of points on each side, and textures that repeat every
/// metre instead of stretching.
fn box_mesh(size: Vec3) -> Mesh {
    box_part(size, Vec3::ZERO, size)
}

/// A box that's part of a bigger one around the middle, so that textures go on
/// from one part to the next.
fn box_part(size: Vec3, middle: Vec3, whole: Vec3) -> Mesh {
    let (mut positions, mut normals, mut uvs, mut indices) = (vec![], vec![], vec![], vec![]);
    let half = size / 2.0;
    for (normal, right) in [
        (Vec3::X, Vec3::NEG_Z),
        (Vec3::NEG_X, Vec3::Z),
        (Vec3::Y, Vec3::X),
        (Vec3::NEG_Y, Vec3::X),
        (Vec3::Z, Vec3::X),
        (Vec3::NEG_Z, Vec3::NEG_X),
    ] {
        let up = normal.cross(right);
        let (width, height) = ((right * size).length(), (up * size).length());
        let cells = |length: f32| ((length / BOX_CELL).ceil() as u32).clamp(1, 64);
        let (columns, rows) = (cells(width), cells(height));
        let first = positions.len() as u32;
        for row in 0..=rows {
            for column in 0..=columns {
                let (u, v) = (column as f32 / columns as f32, row as f32 / rows as f32);
                let at = normal * half + right * (u - 0.5) * width + up * (v - 0.5) * height;
                let at = at + middle;
                positions.push(at.to_array());
                normals.push(normal.to_array());
                let edge = |axis: Vec3| (axis * whole).length() / 2.0;
                uvs.push([at.dot(right) + edge(right), edge(up) - at.dot(up)]);
            }
        }
        for row in 0..rows {
            for column in 0..columns {
                let a = first + row * (columns + 1) + column;
                let b = a + columns + 1;
                indices.extend([a, a + 1, b + 1, a, b + 1, b]);
            }
        }
    }
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uvs)
        .with_inserted_indices(Indices::U32(indices))
}

fn joined(parts: impl IntoIterator<Item = Mesh>) -> Mesh {
    let mut parts = parts.into_iter();
    let mut mesh = parts.next().unwrap_or_else(|| box_mesh(Vec3::ONE));
    for part in parts {
        // They're all made by `box_part`, so they have the same attributes.
        let _ = mesh.merge(&part);
    }
    mesh
}

/// Changes the points of a mesh; `normal` gets the old normal and the new place.
fn bend(mut mesh: Mesh, point: impl Fn(Vec3) -> Vec3, normal: impl Fn(Vec3, Vec3) -> Vec3) -> Mesh {
    let mut places = Vec::new();
    if let Some(VertexAttributeValues::Float32x3(points)) = mesh.attribute_mut(Mesh::ATTRIBUTE_POSITION) {
        for p in points {
            *p = point(Vec3::from(*p)).to_array();
            places.push(Vec3::from(*p));
        }
    }
    if let Some(VertexAttributeValues::Float32x3(normals)) = mesh.attribute_mut(Mesh::ATTRIBUTE_NORMAL) {
        for (n, at) in normals.iter_mut().zip(&places) {
            *n = normal(Vec3::from(*n), *at).to_array();
        }
    }
    // What was pressed flat has no size left.
    if let Some(Indices::U32(indices)) = mesh.indices_mut() {
        let kept = indices.chunks_exact(3).filter(|t| {
            let [a, b, c] = [places[t[0] as usize], places[t[1] as usize], places[t[2] as usize]];
            (b - a).cross(c - a).length_squared() > 1e-12
        });
        *indices = kept.flatten().copied().collect();
    }
    mesh
}

/// A box with its top pressed down towards +Z.
fn ramp_mesh(size: Vec3) -> Mesh {
    let half = size / 2.0;
    let up = Vec3::new(0.0, size.z, size.y).normalize_or(Vec3::Y);
    bend(
        box_mesh(size),
        |p| p.with_y(-half.y + (p.y + half.y) * (half.z - p.z) / size.z.max(1e-4)),
        |n, _| if n.y > 0.5 { up } else { n },
    )
}

fn stairs_mesh(size: Vec3, steps: u32) -> Mesh {
    let (depth, rise) = (size.z / steps as f32, size.y / steps as f32);
    joined((0..steps).map(|i| {
        let height = rise * (i + 1) as f32;
        let middle = Vec3::new(
            0.0,
            (height - size.y) / 2.0,
            size.z / 2.0 - depth * (i as f32 + 0.5),
        );
        box_part(Vec3::new(size.x, height, depth), middle, size)
    }))
}

fn wall_mesh(size: Vec3, hole: Vec2, sill: f32) -> Mesh {
    let width = hole.x.clamp(0.0, size.x);
    let sill = sill.clamp(0.0, size.y);
    let height = hole.y.clamp(0.0, size.y - sill);
    let side = (size.x - width) / 2.0;
    let above = size.y - sill - height;
    let parts = [
        (Vec3::new(side, size.y, size.z), Vec3::new(-(width + side) / 2.0, 0.0, 0.0)),
        (Vec3::new(side, size.y, size.z), Vec3::new((width + side) / 2.0, 0.0, 0.0)),
        (Vec3::new(width, sill, size.z), Vec3::new(0.0, (sill - size.y) / 2.0, 0.0)),
        (Vec3::new(width, above, size.z), Vec3::new(0.0, (size.y - above) / 2.0, 0.0)),
    ];
    let parts = parts.into_iter().filter(|(part, _)| part.min_element() > 1e-3);
    joined(parts.map(|(part, middle)| box_part(part, middle, size)))
}

/// A box bent around into a ring.
fn pipe_mesh(radius: f32, thickness: f32, height: f32) -> Mesh {
    use std::f32::consts::TAU;
    let thickness = thickness.clamp(0.001, radius.max(0.002) * 0.999);
    let sides = 20;
    let around = TAU * radius;
    let flat = |i: u32| {
        // The ends of each piece touch the next one.
        let width = around / sides as f32;
        let middle = Vec3::new(width * (i as f32 + 0.5) - around / 2.0, 0.0, 0.0);
        box_part(Vec3::new(width, height, thickness), middle, Vec3::new(around, height, thickness))
    };
    let angle = |x: f32| x / around * TAU;
    let place = |p: Vec3| {
        let (sin, cos) = angle(p.x).sin_cos();
        let distance = radius - thickness / 2.0 + p.z;
        Vec3::new(sin * distance, p.y, cos * distance)
    };
    let turn = |n: Vec3, at: Vec3| {
        let out = Vec3::new(at.x, 0.0, at.z).normalize_or(Vec3::Z);
        if n.z.abs() > 0.5 { out * n.z } else { n }
    };
    let mut mesh = bend(joined((0..sides).map(flat)), place, turn);
    // The ends of the pieces are inside the pipe.
    let sideways: Vec<bool> = match mesh.attribute(Mesh::ATTRIBUTE_NORMAL) {
        Some(VertexAttributeValues::Float32x3(n)) => n.iter().map(|n| n[0].abs() == 1.0 && n[2] == 0.0).collect(),
        _ => Vec::new(),
    };
    if let Some(Indices::U32(indices)) = mesh.indices_mut() {
        let kept = indices.chunks_exact(3).filter(|t| !t.iter().all(|i| sideways[*i as usize]));
        *indices = kept.flatten().copied().collect();
    }
    mesh
}

/// How to rebuild an object.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ObjectKind {
    /// A glTF file (path relative to `assets/`).
    Model {
        path: String,
        #[serde(default)]
        animated: bool,
        #[serde(default)]
        autoplay: Option<String>,
    },
    Primitive {
        shape: Shape,
        /// sRGB + alpha.
        color: [f32; 4],
        /// Path relative to `assets/`, or [`BUILTIN_CHECKER`].
        #[serde(default)]
        texture: Option<String>,
        #[serde(default = "default_true")]
        vertex_color_is_lighting: bool,
        /// Shows its full colour whatever the lighting: neon tubes, screens.
        /// Place a light next to it to light the room.
        #[serde(default)]
        glow: bool,
        /// Times the brightness of one that glows, lit per pixel
        /// ([`NosMaterial::glow_brightness`]); not written at 1.
        #[serde(default = "default_one", skip_serializing_if = "is_one")]
        glow_brightness: f32,
    },
    PointLight {
        color: [f32; 3],
        intensity: f32,
        range: f32,
        mode: LightMobility,
        /// Metres along X, for light bars and neon tubes.
        #[serde(default)]
        length: f32,
        #[serde(default = "default_true")]
        shadows: bool,
        /// How much it shows in volumetric fog, as a share; not written at 1.
        #[serde(default = "default_one", skip_serializing_if = "is_one")]
        fog_glow: f32,
        /// Lit per pixel, fades evenly instead of as a real lamp
        /// ([`NosPointLight::fades_evenly`]); not written when off.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        fades_evenly: bool,
        /// How fast it dies off ([`NosPointLight::fade_curve`]); not written at
        /// every light's.
        #[serde(default = "usual_fade_curve", skip_serializing_if = "is_usual_fade_curve")]
        fade_curve: f32,
        /// Its shiny spots per pixel ([`NosPointLight::shine`]); not written at 1.
        #[serde(default = "default_one", skip_serializing_if = "is_one")]
        shine: f32,
        /// How much of its light comes back ([`NosPointLight::bounce`]); not
        /// written at 1.
        #[serde(default = "default_one", skip_serializing_if = "is_one")]
        bounce: f32,
        /// How big what shines is, metres across ([`NosPointLight::bulb_size`]);
        /// not written at 0.
        #[serde(default, skip_serializing_if = "is_none_of_it")]
        bulb_size: f32,
        /// Where its shadows start ([`NosPointLight::shadow_offset`]); not written
        /// at every such light's.
        #[serde(default = "usual_shadow_offset", skip_serializing_if = "is_usual_shadow_offset")]
        shadow_offset: f32,
        /// The same on slopes ([`NosPointLight::shadow_offset_on_slopes`]); not
        /// written at every such light's.
        #[serde(default = "usual_offset_on_slopes", skip_serializing_if = "is_usual_offset_on_slopes")]
        shadow_offset_on_slopes: f32,
        /// Its shadows cut its light in volumetric fog
        /// ([`NosPointLight::shadows_in_fog`]); not written when on.
        #[serde(default = "default_true", skip_serializing_if = "Clone::clone")]
        shadows_in_fog: bool,
        /// Its Warmth in kelvin ([`NosPointLight::warmth`]); not written at white's.
        #[serde(default = "white_warmth", skip_serializing_if = "is_white_warmth")]
        warmth: f32,
        /// Shines its colour times its Warmth's ([`NosPointLight::colour_from_warmth`]);
        /// not written when off.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        colour_from_warmth: bool,
        /// The Light groups it's in, as `[1, 3]` ([`NosPointLight::groups`]); not
        /// written for group 1.
        #[serde(default, skip_serializing_if = "LightGroups::is_default")]
        groups: LightGroups,
    },
    /// Shines along the object's forward direction (-Z).
    SpotLight {
        color: [f32; 3],
        intensity: f32,
        range: f32,
        /// Degrees from the middle of the cone to its edge.
        angle: f32,
        mode: LightMobility,
        #[serde(default = "default_true")]
        shadows: bool,
        /// How much it shows in volumetric fog, as a share; not written at 1.
        #[serde(default = "default_one", skip_serializing_if = "is_one")]
        fog_glow: f32,
        /// Lit per pixel, fades evenly instead of as a real lamp
        /// ([`NosPointLight::fades_evenly`]); not written when off.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        fades_evenly: bool,
        /// How fast it dies off ([`NosPointLight::fade_curve`]); not written at
        /// every light's.
        #[serde(default = "usual_fade_curve", skip_serializing_if = "is_usual_fade_curve")]
        fade_curve: f32,
        /// Its shiny spots per pixel ([`NosPointLight::shine`]); not written at 1.
        #[serde(default = "default_one", skip_serializing_if = "is_one")]
        shine: f32,
        /// How much of its light comes back ([`NosPointLight::bounce`]); not
        /// written at 1.
        #[serde(default = "default_one", skip_serializing_if = "is_one")]
        bounce: f32,
        /// How big what shines is, metres across ([`NosPointLight::bulb_size`]);
        /// not written at 0.
        #[serde(default, skip_serializing_if = "is_none_of_it")]
        bulb_size: f32,
        /// Where its shadows start ([`NosPointLight::shadow_offset`]); not written
        /// at every such light's.
        #[serde(default = "usual_spot_shadow_offset", skip_serializing_if = "is_usual_spot_shadow_offset")]
        shadow_offset: f32,
        /// The same on slopes ([`NosPointLight::shadow_offset_on_slopes`]); not
        /// written at every such light's.
        #[serde(default = "usual_spot_offset_on_slopes", skip_serializing_if = "is_usual_spot_offset_on_slopes")]
        shadow_offset_on_slopes: f32,
        /// Its shadows cut its light in volumetric fog
        /// ([`NosPointLight::shadows_in_fog`]); not written when on.
        #[serde(default = "default_true", skip_serializing_if = "Clone::clone")]
        shadows_in_fog: bool,
        /// Its Warmth in kelvin ([`NosPointLight::warmth`]); not written at white's.
        #[serde(default = "white_warmth", skip_serializing_if = "is_white_warmth")]
        warmth: f32,
        /// Shines its colour times its Warmth's ([`NosPointLight::colour_from_warmth`]);
        /// not written when off.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        colour_from_warmth: bool,
        /// The Light groups it's in, as `[1, 3]` ([`NosPointLight::groups`]); not
        /// written for group 1.
        #[serde(default, skip_serializing_if = "LightGroups::is_default")]
        groups: LightGroups,
    },
    /// The sun or moon, shining along the object's forward direction (-Z) on
    /// the whole level; the first shown counts ([`crate::render::world_light`]).
    DirectionalLight(NosDirectionalLight),
    /// The light from all around, on the whole level; the first shown counts.
    AmbientLight(NosAmbientLight),
    /// The level's fog, thinning out above the object's height; the first shown
    /// counts.
    HeightFog(NosHeightFog),
    /// A TV; `video` is a path relative to `assets/` or `None` for the test pattern.
    /// With `camera`, it shows what the Camera object of that name sees instead.
    Tv {
        video: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        camera: Option<String>,
    },
    /// A security camera, shown on TVs tuned to it.
    Camera(SecurityCamera),
    /// Plays a sequence: as play starts, or when it's sent `play`
    /// ([`crate::anim::sequence::PlacedSequence`]; Unreal: a Level Sequence Actor).
    SequencePlayer(crate::anim::sequence::PlacedSequence),
    /// A flat panel that shows widgets: a sign, a screen, a keypad. Game code
    /// fills it (`widgets.create_on_panel`). Called `Widget` in older level files.
    #[serde(alias = "Widget")]
    Panel(PlacedWidget),
    /// A sound that comes from here.
    Sound(SoundSource),
    /// A box with its own echo.
    SoundZone(SoundZone),
    /// A box whose screen effects work while the view is in it.
    PostProcessVolume(PostProcessVolume),
    /// A box the lightmap bake keeps its light probes and bounce to
    /// ([`crate::lightmap::BakeBounds`]).
    BakeBounds(crate::lightmap::BakeBounds),
    /// A box the level's navigation mesh is built in
    /// ([`crate::nav::NavigationBounds`]).
    NavigationBounds(crate::nav::NavigationBounds),
    Sky(Sky),
    Clouds(Clouds),
    Particles(Particles),
    /// The player (controller + capsule).
    Player,
    /// A stand-in person, to attach character classes to before there's a model.
    Mannequin,
    Empty,
}

impl ObjectKind {
    /// Whether an object of this kind casts shadows unless set otherwise: all
    /// but the Player, whose stand-in body has the view and anything held at
    /// the eyes (a flashlight) inside it, so it would shadow all they light.
    /// Unreal's Character has no body of its own (its capsule is hidden in
    /// game).
    pub fn casts_shadow(&self) -> bool {
        !matches!(self, ObjectKind::Player)
    }

    /// The file in `assets/` this is made from.
    pub fn asset_path_mut(&mut self) -> Option<&mut String> {
        match self {
            Self::Model { path, .. } => Some(path),
            Self::Primitive { texture, .. } => texture.as_mut(),
            Self::Tv { video, .. } => video.as_mut(),
            Self::Sound(source) => Some(&mut source.sound),
            Self::Sky(sky) => sky.texture.as_mut(),
            Self::Particles(particles) => particles.texture.as_mut(),
            _ => None,
        }
    }

    /// The event calls it sends of its own, as a class's event call fields: a
    /// Sequence Player's When Finished. Their objects are found as play reaches it
    /// (`actor::object_ref::find_called`), or among a prefab's made with it.
    pub(crate) fn event_calls(&self) -> &[crate::actor::EventCall] {
        match self {
            Self::SequencePlayer(placed) => &placed.when_finished,
            _ => &[],
        }
    }

    /// Every file in `assets/` it names: the one it's made from, a Camera's or
    /// Post Process Volume's Post Process Materials' shaders, a Sequence Player's
    /// sequence. What moving or renaming one of those files changes.
    pub fn asset_paths_mut(&mut self) -> Vec<&mut String> {
        match self {
            Self::SequencePlayer(placed) => vec![&mut placed.sequence],
            Self::Camera(SecurityCamera { effects, .. }) | Self::PostProcessVolume(PostProcessVolume { effects, .. }) => {
                effects.iter_mut().map(|e| &mut e.shader).collect()
            }
            kind => kind.asset_path_mut().into_iter().collect(),
        }
    }
}

fn default_true() -> bool {
    true
}

fn default_one() -> f32 {
    1.0
}

pub(crate) fn is_one(value: &f32) -> bool {
    *value == 1.0
}

fn usual_fade_curve() -> f32 {
    FADE_CURVE
}

fn is_usual_fade_curve(curve: &f32) -> bool {
    *curve == FADE_CURVE
}

fn is_none_of_it(value: &f32) -> bool {
    *value == 0.0
}

fn usual_shadow_offset() -> f32 {
    SHADOW_OFFSET
}

fn is_usual_shadow_offset(metres: &f32) -> bool {
    *metres == SHADOW_OFFSET
}

fn usual_offset_on_slopes() -> f32 {
    SHADOW_OFFSET_ON_SLOPES
}

fn is_usual_offset_on_slopes(pixels: &f32) -> bool {
    *pixels == SHADOW_OFFSET_ON_SLOPES
}

fn usual_spot_shadow_offset() -> f32 {
    SPOT_SHADOW_OFFSET
}

fn is_usual_spot_shadow_offset(metres: &f32) -> bool {
    *metres == SPOT_SHADOW_OFFSET
}

fn usual_spot_offset_on_slopes() -> f32 {
    SPOT_SHADOW_OFFSET_ON_SLOPES
}

fn is_usual_spot_offset_on_slopes(pixels: &f32) -> bool {
    *pixels == SPOT_SHADOW_OFFSET_ON_SLOPES
}

fn white_warmth() -> f32 {
    WHITE_WARMTH
}

fn is_white_warmth(kelvin: &f32) -> bool {
    *kelvin == WHITE_WARMTH
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct BlobShadowData {
    pub radius: f32,
    pub opacity: f32,
    pub max_distance: f32,
}

impl From<BlobShadowData> for BlobShadow {
    fn from(b: BlobShadowData) -> Self {
        Self {
            radius: b.radius,
            opacity: b.opacity,
            max_distance: b.max_distance,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct OrbitData {
    pub center: [f32; 3],
    pub radius: f32,
    pub speed: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LevelObjectData {
    pub name: String,
    /// Where it is in the editor's list: "Kitchen/Lights", or empty.
    #[serde(default)]
    pub folder: String,
    /// Where it is: in the level, or from what [`attach`](Self::attach) attaches it to
    /// (that object, or the point of it), as Unreal's relative transform.
    pub transform: TransformData,
    /// What it's attached to in the level, so it moves with that: another object, by its
    /// name, at a point of its model or none. Not written when it isn't attached (older
    /// levels read as before). Unreal: `USceneComponent::AttachParent` and
    /// `AttachSocketName` of an actor's root.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attach: Option<LevelAttach>,
    pub kind: ObjectKind,
    #[serde(default)]
    pub static_geometry: bool,
    #[serde(default)]
    pub blob_shadow: Option<BlobShadowData>,
    #[serde(default)]
    pub orbit: Option<OrbitData>,
    #[serde(default)]
    pub flicker: bool,
    /// Moves physically while playing.
    #[serde(default)]
    pub physics: Option<PhysicsProp>,
    /// Sound file or folder for steps on it; empty is silent.
    #[serde(default)]
    pub footsteps: String,
    /// For an animated model: the Animation States file it plays from the start of play
    /// in place of its clip ("" for none; game code can change it; changed while playing,
    /// from the next Play). Unreal: a skeletal mesh component's Anim Class.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub animation_states: String,
    /// Game code attached to it.
    #[serde(default)]
    pub actor: Option<ActorData>,
    /// What it sees and hears while playing, its class told as something is sensed
    /// and lost (Properties > Perception; [`crate::actor::Perception`]). Not written
    /// while it has no sense. Unreal: an AI Perception component's senses.
    #[serde(default, skip_serializing_if = "Perception::is_none")]
    pub perception: Perception,
    /// Not shown in the editor. The game does show it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden_in_editor: bool,
    /// Changes to its materials.
    #[serde(default, skip_serializing_if = "Look::is_default")]
    pub look: Look,
    /// The material files shown in its slots in place of their own, by slot: the name of a
    /// part's material from Blender, or [`crate::material::SHAPE_SLOT`] for a shape's one
    /// ([`crate::material`]). Its look changes them as it did its own. Not written when
    /// there are none (older levels read as before). Unreal: a mesh component's Override
    /// Materials.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub materials: std::collections::BTreeMap<String, String>,
    /// Not shown while playing, but it's still there: invisible walls.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden_in_game: bool,
    /// How it collides: its collision filter (what it is, and what it blocks,
    /// overlaps or ignores), whether it sets off volumes and whether its class
    /// hears its hits ([`crate::collision`]). Read it with
    /// [`LevelObjectData::collision_settings`].
    #[serde(default, skip_serializing_if = "ObjectCollision::is_default")]
    pub collision: ObjectCollision,
    /// An older file's "not solid": everything went through it. Read as the No
    /// Collision filter where `collision` chooses none
    /// ([`LevelObjectData::collision_settings`]); never written.
    #[serde(default, skip_serializing)]
    pub no_collision: bool,
    /// Whether the level's navigation mesh is built round it, as round all that's
    /// solid; off for what opens or moves out of the way, as a door, so characters
    /// find their way through where it is ([`crate::nav::AffectsNoNavigation`]
    /// when off). Its components too. Not written when on. Unreal: a primitive
    /// component's Can Ever Affect Navigation.
    #[serde(default = "default_true", skip_serializing_if = "Clone::clone")]
    pub affects_navigation: bool,
    /// Moves of characters that come to it tell their class
    /// (`on_move_reached_link`), as for a door to open on the way
    /// ([`crate::nav::NavigationLink`] when on). Not written when off. Unreal: a Nav
    /// Link Proxy's smart link, or a nav area on a door.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub navigation_link: bool,
    /// Can't be selected in the viewport, moved or deleted.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub locked: bool,
    /// Whether it stops lights' light, leaving a shadow ([`CastsNoShadow`]
    /// when not); `None` as its kind does ([`ObjectKind::casts_shadow`]).
    /// Read it with [`LevelObjectData::casts_shadow`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub casts_shadow: Option<bool>,
    /// The Light groups it's in, as `[1, 3]`: only lights that share one with it
    /// light it and its parts ([`crate::render::light_groups`]). Not written for
    /// group 1. A light's own, what it lights, are in its kind.
    #[serde(default, skip_serializing_if = "LightGroups::is_default")]
    pub light_groups: LightGroups,
    /// For a model with many copies of a mesh: those set otherwise than the
    /// default ([`CopyChoices`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub copies: Vec<CopySettings>,
    /// Its parts are hidden further than this many metres from the camera
    /// ([`HideBeyond`]); `None` for never.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hide_beyond: Option<f32>,
    /// Its lightmaps' texels a metre, for all its parts, in place of the project's
    /// ([`crate::lightmap::LightmapResolution`]); `None` for the project's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lightmap_resolution: Option<f32>,
    /// What game code finds it by: `Door`, `Pickup`, `Item.Key.Red`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    /// A space that blocks nothing and tells its class what comes in and goes out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub volume: Option<CollisionVolume>,
    /// What it holds besides its own kind (its root), each with its own place from it: a
    /// model, a light, a sound, particles or a collision volume ([`components`]). Not
    /// written when there are none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub components: Vec<ObjectComponentData>,
    /// The game's own components on it ([`crate::game_state`]), by their type's name
    /// (`Hatch`), each written as Bevy's reflection writes it: `"(open: false, angle:
    /// 95.0)"`. Not written when there are none (older levels read as before). Unreal:
    /// the `UPROPERTY` values of an actor's components saved with the map.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub game_components: std::collections::BTreeMap<String, String>,
}

impl LevelObjectData {
    /// Every text in it that may be the path of an asset.
    pub fn asset_paths_mut(&mut self) -> Vec<&mut String> {
        let mut paths = self.kind.asset_paths_mut();
        paths.push(&mut self.footsteps);
        paths.push(&mut self.animation_states);
        paths.extend(self.look.texture.as_mut());
        paths.extend(self.look.layers.files_mut());
        paths.extend(self.materials.values_mut());
        paths.extend(self.physics.as_mut().map(|prop| &mut prop.hit_sound));
        if let Some(actor) = &mut self.actor {
            paths.extend(actor.texts_mut());
        }
        for component in &mut self.components {
            paths.extend(component.kind.asset_paths_mut());
            paths.push(&mut component.animation_states);
            if let Some(actor) = &mut component.actor {
                paths.extend(actor.texts_mut());
            }
        }
        paths
    }

    /// Every name of another object of the level it keeps: a TV's Camera, a
    /// Sequence Player's When Finished objects, its class's fields that name an object, and its components' classes'
    /// (`classes` says which). What
    /// renaming that object changes.
    pub fn object_names_mut<'a>(&'a mut self, classes: &'a ActorRegistry) -> Vec<&'a mut String> {
        let mut names: Vec<&mut String> = Vec::new();
        match &mut self.kind {
            ObjectKind::Tv { camera: Some(camera), .. } => names.push(camera),
            ObjectKind::SequencePlayer(placed) => names.extend(placed.when_finished.iter_mut().map(|call| call.object.name_mut())),
            _ => {}
        }
        if let Some(attach) = &mut self.attach {
            names.push(&mut attach.to);
        }
        let components = self.components.iter_mut().filter_map(|c| c.actor.as_mut());
        for actor in self.actor.iter_mut().chain(components) {
            if let Some(class) = classes.0.get(&actor.class) {
                names.extend(actor.object_names_mut(class));
            }
        }
        names
    }

    pub fn new(name: impl Into<String>, transform: Transform, kind: ObjectKind) -> Self {
        Self {
            name: name.into(),
            folder: String::new(),
            transform: (&transform).into(),
            attach: None,
            kind,
            static_geometry: false,
            blob_shadow: None,
            orbit: None,
            flicker: false,
            physics: None,
            footsteps: String::new(),
            animation_states: String::new(),
            actor: None,
            perception: Perception::default(),
            hidden_in_editor: false,
            hidden_in_game: false,
            look: Look::default(),
            materials: default(),
            collision: ObjectCollision::default(),
            no_collision: false,
            affects_navigation: true,
            navigation_link: false,
            locked: false,
            casts_shadow: None,
            light_groups: default(),
            copies: Vec::new(),
            hide_beyond: None,
            lightmap_resolution: None,
            tags: Vec::new(),
            volume: None,
            components: Vec::new(),
            game_components: default(),
        }
    }

    /// How it collides: `collision`, with an older file's `no_collision` as the
    /// No Collision filter if `collision` chooses none.
    pub fn collision_settings(&self) -> ObjectCollision {
        let mut settings = self.collision.clone();
        if self.no_collision && settings.filter.trim().is_empty() {
            settings.filter = CollisionFilter::NO_COLLISION.to_owned();
        }
        settings
    }

    /// What it is, for the collision filter it has by default: the player is a
    /// character, one with physics a physics object, else Static or Movable by
    /// its Mobility. (A class may make it a character while playing.)
    pub fn collision_role(&self) -> ObjectRole {
        match (&self.kind, self.physics.is_some(), self.static_geometry) {
            (ObjectKind::Player, ..) => ObjectRole::Character,
            (_, true, _) => ObjectRole::PhysicsObject,
            (_, _, true) => ObjectRole::Static,
            _ => ObjectRole::Movable,
        }
    }

    /// Whether it casts shadows: as set, else as its kind does.
    pub fn casts_shadow(&self) -> bool {
        self.casts_shadow.unwrap_or_else(|| self.kind.casts_shadow())
    }

    pub fn in_folder(mut self, folder: &str) -> Self {
        self.folder = folder.into();
        self
    }

    pub fn with_actor(mut self, actor: ActorData) -> Self {
        self.actor = Some(actor);
        self
    }

    pub fn with_volume(mut self, volume: CollisionVolume) -> Self {
        self.volume = Some(volume);
        self
    }

    pub fn with_physics(mut self, mass: f32) -> Self {
        self.physics = Some(PhysicsProp { mass, ..default() });
        self
    }

    pub fn with_static(mut self) -> Self {
        self.static_geometry = true;
        self
    }

    pub fn with_blob_shadow(mut self) -> Self {
        let b = BlobShadow::default();
        self.blob_shadow = Some(BlobShadowData {
            radius: b.radius,
            opacity: b.opacity,
            max_distance: b.max_distance,
        });
        self
    }
}

// ---------------------------------------------------------------------------
// Runtime
// ---------------------------------------------------------------------------

/// Marks a root entity that belongs to the level and how to rebuild it.
#[derive(Component, Clone, Debug)]
pub struct LevelObject(pub ObjectKind);

/// [`LevelObjectData::folder`] of an object that's in one.
#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct Folder(pub String);

/// What an object is attached to in the level ([`LevelObjectData::attach`]), and on
/// the object while it is: another object of the level, by its name, and a point of
/// that one's model (a bone, an empty, a point added in the Model tab; "" for the
/// object itself). Moves with it in the editor and while playing; game code letting go
/// of it (`transform.detach`) or attaching it elsewhere takes this off until Stop.
/// Unreal: an actor's root `AttachParent` and `AttachSocketName`.
#[derive(Component, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LevelAttach {
    /// The object's name.
    pub to: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub point: String,
}

impl LevelAttach {
    /// Attached to `to` itself.
    pub fn to(object: impl Into<String>) -> Self {
        Self { to: object.into(), point: String::new() }
    }
}

/// Whether `object` is attached to another of `objects` (placed together: a prefab,
/// what's pasted), so its place is from that one, not in the level.
pub fn attached_among(object: &LevelObjectData, objects: &[LevelObjectData]) -> bool {
    object.attach.as_ref().is_some_and(|attach| objects.iter().any(|other| other.name == attach.to && other.name != object.name))
}

/// Where each of `objects`, placed together, is in the level: one attached to another
/// of them from where that one is (to a point of its model, as from the model itself:
/// its parts aren't known here).
pub fn places_together(objects: &[LevelObjectData]) -> Vec<Transform> {
    let place_of = |mut i: usize| {
        let mut place = Transform::from(&objects[i].transform);
        // At most as many steps as there are objects: a loop goes no further.
        for _ in 0..objects.len() {
            let Some(attach) = objects[i].attach.as_ref().filter(|_| attached_among(&objects[i], objects)) else { break };
            let Some(up) = objects.iter().position(|o| o.name == attach.to) else { break };
            place = Transform::from(&objects[up].transform).mul_transform(place);
            i = up;
        }
        place
    };
    (0..objects.len()).map(place_of).collect()
}

/// The objects of the level, as saved: those not on another (parts of a model, objects
/// game code attached while playing) and those attached in the level.
pub type InLevel = (With<LevelObject>, Or<(Without<ChildOf>, With<LevelAttach>)>);

/// [`LevelObjectData::tags`] of an object that has any.
#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct Tags(pub Vec<String>);

impl Tags {
    /// Whether one of them is `tag` or starts with `tag` and a dot:
    /// `Item.Key` matches `Item.Key.Red`, not `Item.Keypad`.
    pub fn has(&self, tag: &str) -> bool {
        self.0.iter().any(|t| tag_matches(t, tag))
    }
}

/// Whether `tag` is `wanted` or one under it (`Item.Key.Red` is under `Item.Key`).
pub fn tag_matches(tag: &str, wanted: &str) -> bool {
    let wanted = wanted.trim();
    !wanted.is_empty()
        && tag.strip_prefix(wanted).is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
}

/// One tag as it's kept: without spaces or dots around it (`" .Door "` is `Door`).
pub fn clean_tag(tag: &str) -> &str {
    tag.trim().trim_matches(|c: char| c == '.' || c.is_whitespace())
}

/// Tags as game code keeps them (`tags.add`): each [`clean_tag`], without empty
/// ones or the same one twice.
pub fn clean_tags(tags: &[String]) -> Vec<String> {
    let mut clean: Vec<String> = Vec::new();
    for tag in tags.iter().map(|t| clean_tag(t)) {
        if !tag.is_empty() && !clean.iter().any(|t| t == tag) {
            clean.push(tag.to_owned());
        }
    }
    clean
}

/// [`LevelObjectData::hidden_in_editor`].
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct HiddenInEditor;

/// [`LevelObjectData::hidden_in_game`].
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct HiddenInGame;

/// On an object whose collision filter blocks and overlaps nothing (No
/// Collision): it gets no colliders while playing. Set by
/// `collision::resolve_collision` from its filter.
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct NoCollision;

/// [`LevelObjectData::locked`].
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct Locked;

/// [`Level::folders`] of the open level.
#[derive(Resource, Default, Clone, Debug, PartialEq, Eq)]
pub struct LevelFolders(pub Vec<String>);

/// Position in the level's list. Later objects get higher numbers.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ListOrder(pub u64);

#[derive(Resource, Default)]
struct NextListOrder(u64);

#[derive(Event, Clone, Debug)]
pub enum LevelCommand {
    /// Write the level to this file. Refused while playing, so a game never saves over its level.
    Save(PathBuf),
    Load(PathBuf),
    /// Replace the world with an in-memory level (e.g. `Level::empty`, the demo).
    Replace(Level),
}

#[derive(Resource, Default, Clone, Debug)]
pub struct CurrentLevel {
    pub name: String,
    /// File the level was loaded from / saved to.
    pub path: Option<PathBuf>,
    /// Result of the last save / load, for the UI.
    pub message: Option<String>,
    /// Goes up every time the world is replaced (load / new level).
    pub generation: u32,
    /// Goes up every time it's saved.
    pub saves: u32,
}

/// The level a game started on its own opens: `--level file` on its command
/// line, else the project's start level ([`ProjectSettings::start_level`]);
/// none if neither is given. Unreal: a map on the command line, else the
/// project's Game Default Map.
pub fn level_to_start(project: &ProjectSettings, args: &[String]) -> Option<PathBuf> {
    let asked = args.iter().position(|a| a == "--level").and_then(|i| args.get(i + 1));
    asked.map(PathBuf::from).or_else(|| project.start_level())
}

/// A game started on its own (`NosEnginePlugin` in [`EngineMode::Playing`])
/// opens [`level_to_start`] at once, as Unreal's game engine opens its default
/// map; without one the world stays empty, said in the log.
pub(crate) fn open_start_level(project: Res<ProjectSettings>, mut levels: EventWriter<LevelCommand>, mut commands: Commands) {
    let args: Vec<String> = std::env::args().collect();
    if let Some(place) = StartAt::in_args(&args) {
        commands.insert_resource(place);
    }
    match level_to_start(&project, &args) {
        Some(path) => drop(levels.write(LevelCommand::Load(path))),
        None => warn!("No start level: choose one in Project Settings > Levels, or start with --level <file>"),
    }
}

/// `assets/levels/<name>.level.ron`
pub fn level_path(name: &str) -> PathBuf {
    asset_root()
        .join("levels")
        .join(format!("{name}.{LEVEL_EXTENSION}"))
}

/// Gives an object [`Tags`] as the level has them, each [`clean_tag`]; none
/// takes them away. An empty tag or the same one twice stay, as in Unreal's
/// `Tags` array (Details adds an empty one with + and copies one with
/// Duplicate); an empty tag matches nothing.
pub fn set_tags(entity: &mut EntityWorldMut, tags: &[String]) {
    let tags: Vec<String> = tags.iter().map(|t| clean_tag(t).to_owned()).collect();
    if tags.is_empty() {
        entity.remove::<Tags>();
    } else if entity.get::<Tags>().is_none_or(|t| t.0 != tags) {
        entity.insert(Tags(tags));
    }
}

/// Gives an object what the level has set for its copies and for hiding it with
/// distance.
fn set_distances(entity: &mut EntityWorldMut, data: &LevelObjectData) {
    let choices = CopyChoices(data.copies.clone());
    if choices.0.is_empty() {
        entity.remove::<CopyChoices>();
    } else if entity.get::<CopyChoices>() != Some(&choices) {
        entity.insert(choices);
    }
    match data.hide_beyond.map(HideBeyond) {
        None => drop(entity.remove::<HideBeyond>()),
        Some(beyond) if entity.get::<HideBeyond>() == Some(&beyond) => {}
        Some(beyond) => drop(entity.insert(beyond)),
    }
    let resolution = data.lightmap_resolution.map(|texels| crate::lightmap::LightmapResolution(crate::lightmap::clamp_lightmap_texels(texels)));
    match resolution {
        None => drop(entity.remove::<crate::lightmap::LightmapResolution>()),
        Some(own) if entity.get::<crate::lightmap::LightmapResolution>() == Some(&own) => {}
        Some(own) => drop(entity.insert(own)),
    }
}

/// An object's senses as placed: none, or [`Perception`] with them.
fn set_perception(entity: &mut EntityWorldMut, perception: &Perception) {
    if perception.is_none() {
        entity.remove::<Perception>();
    } else if entity.get::<Perception>() != Some(perception) {
        entity.insert(perception.clone());
    }
}

/// Adds or removes a component that's only there or not.
pub fn set_marker<T: Component>(entity: &mut EntityWorldMut, marker: T, on: bool) {
    if on != entity.contains::<T>() {
        if on {
            entity.insert(marker);
        } else {
            entity.remove::<T>();
        }
    }
}

/// Gives an object its collision settings ([`ObjectCollision`]), kept on it only
/// if they aren't all as by default.
fn set_collision(entity: &mut EntityWorldMut, data: &LevelObjectData) {
    let settings = data.collision_settings();
    if settings.is_default() {
        entity.remove::<ObjectCollision>();
    } else if entity.get::<ObjectCollision>() != Some(&settings) {
        entity.insert(settings);
    }
}

/// Puts an object in these Light groups: kept on it only if they aren't the usual.
pub(crate) fn set_light_groups(entity: &mut EntityWorldMut, groups: LightGroups) {
    if groups.is_default() {
        entity.remove::<LightGroups>();
    } else if entity.get::<LightGroups>() != Some(&groups) {
        entity.insert(groups);
    }
}

/// Applies [`HiddenInEditor`] and [`HiddenInGame`] when the mode or one of them
/// changes. In between, code may show and hide objects.
#[allow(clippy::type_complexity)]
fn show_or_hide(
    mode: Res<State<EngineMode>>,
    marked: Query<Entity, Or<(With<HiddenInEditor>, With<HiddenInGame>)>>,
    new: Query<Entity, Or<(Added<HiddenInEditor>, Added<HiddenInGame>)>>,
    mut not_in_editor: RemovedComponents<HiddenInEditor>,
    mut not_in_game: RemovedComponents<HiddenInGame>,
    mut objects: Query<(&mut Visibility, Has<HiddenInEditor>, Has<HiddenInGame>, Has<Attached>)>,
) {
    let editing = *mode.get() == EngineMode::Editing;
    let mut changed: Vec<Entity> = not_in_editor.read().chain(not_in_game.read()).collect();
    if mode.is_changed() {
        changed.extend(&marked);
    } else {
        changed.extend(&new);
    }
    for entity in changed {
        if let Ok((mut visibility, in_editor, in_game, attached)) = objects.get_mut(entity) {
            let hidden = if editing { in_editor } else { in_game };
            visibility.set_if_neq(shown_or_hidden(!hidden, attached));
        }
    }
}

/// An object that's attached to another is hidden by itself only.
fn shown_or_hidden(shown: bool, attached: bool) -> Visibility {
    match (shown, attached) {
        (false, _) => Visibility::Hidden,
        (true, false) => Visibility::Inherited,
        (true, true) => Visibility::Visible,
    }
}

/// Shows or hides an object of the level while playing, as its [`HiddenInGame`] does,
/// so that's what Properties shows and Stop puts back; or a part of one.
pub(crate) fn set_shown(object: &mut EntityWorldMut, shown: bool) {
    if object.contains::<LevelObject>() {
        set_marker(object, HiddenInGame, !shown);
    }
    let attached = object.contains::<Attached>();
    if object.contains::<Visibility>() {
        object.insert(shown_or_hidden(shown, attached));
    }
}

/// Spawns one object (and its children) into the world.
pub fn spawn_object(world: &mut World, data: &LevelObjectData) -> Entity {
    let transform = Transform::from(&data.transform);
    let mut next = world.get_resource_or_init::<NextListOrder>();
    let order = ListOrder(next.0);
    next.0 += 1;
    let id = world
        .spawn((
            Name::new(data.name.clone()),
            transform,
            Visibility::default(),
            LevelObject(data.kind.clone()),
            order,
        ))
        .id();

    match &data.kind {
        ObjectKind::Model {
            path,
            animated,
            autoplay,
        } => {
            let server = world.resource::<AssetServer>().clone();
            if *animated {
                world.entity_mut(id).insert(AnimatedModel {
                    gltf: server.load(path.clone()),
                    autoplay: autoplay.clone(),
                });
            } else {
                world.entity_mut(id).insert(SceneRoot(
                    server.load(GltfAssetLabel::Scene(0).from_asset(path.clone())),
                ));
            }
        }
        ObjectKind::Primitive { shape, .. } => {
            let server = world.get_resource::<AssetServer>().cloned();
            let material = primitive_material(&data.kind, server.as_ref(), &mut world.resource_mut::<Assets<Image>>());
            let mesh = world.resource_mut::<Assets<Mesh>>().add(shape.mesh());
            let material = world.resource_mut::<Assets<NosMaterial>>().add(material.unwrap_or_default());
            world
                .entity_mut(id)
                .insert((Mesh3d(mesh), MeshMaterial3d(material), MadeOf(shape.clone())));
        }
        ObjectKind::PointLight { .. } | ObjectKind::SpotLight { .. } => {
            let light = light_from_kind(&data.kind).unwrap_or_default();
            if data.flicker {
                world.entity_mut(id).insert(DemoFlicker {
                    base_intensity: light.intensity,
                });
            }
            world.entity_mut(id).insert(light);
        }
        ObjectKind::Sound(source) => {
            world.entity_mut(id).insert(source.clone());
        }
        ObjectKind::Tv { video, camera } => build_tv(world, id, video.as_deref(), camera.as_deref()),
        ObjectKind::Player => {
            // A stand-in for the game's own model; casts no shadow unless set
            // to ([`ObjectKind::casts_shadow`]).
            build_mannequin(world, id, Color::srgb(0.85, 0.75, 0.3));
            // Faces the way it looks, as Unreal's characters do by default
            // (`bUseControllerRotationYaw`); game code can change it.
            let character = Character { face_movement: false, ..default() };
            world.entity_mut(id).insert((character, PlayerController::default()));
        }
        ObjectKind::Mannequin => {
            build_mannequin(world, id, Color::srgb(0.6, 0.6, 0.65));
        }
        // `render::sky`, `render::world_light`, `particles`, `sound::zone`, `render::post_process_volume` and `nav::build` look at the kind.
        // `widget::world` builds its panel.
        // `actor::sequences` plays a Sequence Player's.
        ObjectKind::Empty | ObjectKind::Camera(_) | ObjectKind::SequencePlayer(_) | ObjectKind::Panel(_) | ObjectKind::SoundZone(_) | ObjectKind::PostProcessVolume(_) | ObjectKind::BakeBounds(_) | ObjectKind::NavigationBounds(_) | ObjectKind::Sky(_) | ObjectKind::Clouds(_) | ObjectKind::Particles(_) => {}
        ObjectKind::DirectionalLight(_) | ObjectKind::AmbientLight(_) | ObjectKind::HeightFog(_) => {}
    }

    let mut entity = world.entity_mut(id);
    if !data.folder.is_empty() {
        entity.insert(Folder(data.folder.clone()));
    }
    if data.static_geometry {
        entity.insert(StaticGeometry);
    }
    if let Some(b) = data.blob_shadow {
        entity.insert(BlobShadow::from(b));
    }
    if let Some(prop) = &data.physics {
        entity.insert(prop.clone());
    }
    if !data.footsteps.is_empty() {
        entity.insert(Footsteps(data.footsteps.clone()));
    }
    if !data.animation_states.is_empty() {
        entity.insert(ModelStates(data.animation_states.clone()));
    }
    set_tags(&mut entity, &data.tags);
    if let Some(actor) = &data.actor {
        entity.insert(actor.clone());
    }
    if let Some(volume) = &data.volume {
        entity.insert(volume.clone());
    }
    if data.look.is_default() {
        entity.remove::<Look>();
    } else if entity.get::<Look>() != Some(&data.look) {
        entity.insert(data.look.clone());
    }
    set_material_slots(&mut entity, &data.materials);
    set_marker(&mut entity, HiddenInEditor, data.hidden_in_editor);
    set_marker(&mut entity, HiddenInGame, data.hidden_in_game);
    set_collision(&mut entity, data);
    set_marker(&mut entity, AffectsNoNavigation, !data.affects_navigation);
    set_marker(&mut entity, NavigationLink, data.navigation_link);
    set_perception(&mut entity, &data.perception);
    set_marker(&mut entity, Locked, data.locked);
    set_marker(&mut entity, CastsNoShadow, !data.casts_shadow());
    set_light_groups(&mut entity, data.light_groups);
    set_distances(&mut entity, data);
    if let Some(o) = data.orbit {
        entity.insert(DemoOrbit {
            center: Vec3::from_array(o.center),
            radius: o.radius,
            speed: o.speed,
        });
    }
    if !data.components.is_empty() {
        components::set_components(world, id, &data.components);
    }
    if !data.game_components.is_empty() {
        crate::game_state::set_game_components(world, id, &data.game_components);
    }
    // What names it by its name, spawned before it.
    crate::game_state::object_names::object_came(world, id);
    if data.attach.is_some() {
        crate::actor::set_level_attach(world, id, data.attach.as_ref(), transform);
    }
    id
}

/// Removes an object of the level. The objects attached to it aren't removed with it
/// (Bevy's children are): with `let_go` they're let go of where they are and stay so,
/// as Unreal's when their parent is deleted; else they wait, where they are from it, for
/// an object of its name to attach to again (it's being built anew).
pub fn despawn_object(world: &mut World, entity: Entity, let_go: bool) {
    let on_it: Vec<Entity> = world
        .get::<Children>(entity)
        .map(|children| children.iter().filter(|c| world.get::<LevelObject>(*c).is_some()).collect())
        .unwrap_or_default();
    for child in on_it {
        if let_go {
            crate::actor::detach_from(world, child);
        } else {
            crate::actor::wait_to_attach(world, child);
        }
    }
    if let Ok(entity) = world.get_entity_mut(entity) {
        entity.despawn();
    }
}

/// Gives an object the material files its slots show ([`MaterialSlots`]), changed only
/// where they differ; one asked for in every slot before its model came is forgotten.
pub(crate) fn set_material_slots(entity: &mut EntityWorldMut, slots: &std::collections::BTreeMap<String, String>) {
    entity.remove::<crate::material::EverySlot>();
    if slots.is_empty() {
        entity.remove::<MaterialSlots>();
    } else if entity.get::<MaterialSlots>().is_none_or(|now| now.0 != *slots) {
        entity.insert(MaterialSlots(slots.clone()));
    }
}

/// The material of a primitive; `None` for other kinds.
pub(crate) fn primitive_material(
    kind: &ObjectKind,
    server: Option<&AssetServer>,
    images: &mut Assets<Image>,
) -> Option<NosMaterial> {
    let ObjectKind::Primitive { color, texture, vertex_color_is_lighting, glow, glow_brightness, .. } = kind else {
        return None;
    };
    let texture = texture.as_deref().and_then(|path| match path {
        BUILTIN_CHECKER => Some(images.add(checker_image(256, 16, [150, 140, 120], [100, 94, 84]))),
        path => Some(server?.load(path.to_owned())),
    });
    let [r, g, b, a] = *color;
    Some(NosMaterial {
        texture,
        base_color: Color::srgba(r, g, b, a),
        vertex_color_is_lighting: *vertex_color_is_lighting,
        unlit: *glow,
        glow_brightness: *glow_brightness,
        alpha_mode: if a < 1.0 { AlphaMode::Blend } else { AlphaMode::Opaque },
        ..default()
    })
}

/// A person-sized capsule standing on the object's position: its body.
fn build_mannequin(world: &mut World, id: Entity, color: Color) -> Entity {
    let material = world.resource_mut::<Assets<NosMaterial>>().add(NosMaterial {
        base_color: color,
        vertex_color_is_lighting: false,
        ..default()
    });
    let capsule = world
        .resource_mut::<Assets<Mesh>>()
        .add(Capsule3d::new(0.4, 1.0));
    let body = world
        .spawn((Name::new("Body"), Mesh3d(capsule), MeshMaterial3d(material), Transform::from_xyz(0.0, 0.9, 0.0)))
        .id();
    world.entity_mut(id).add_child(body);
    body
}

fn build_tv(world: &mut World, id: Entity, video: Option<&str>, camera: Option<&str>) {
    let source = match video {
        Some(path) => VideoSource::File(asset_root().join(path)),
        None => VideoSource::TestPattern,
    };
    let body = world.resource_mut::<Assets<NosMaterial>>().add(NosMaterial {
        base_color: Color::srgb(0.15, 0.14, 0.13),
        ..default()
    });
    let (stand, case, screen) = {
        let mut meshes = world.resource_mut::<Assets<Mesh>>();
        (
            meshes.add(Cuboid::new(2.2, 0.8, 0.8)),
            meshes.add(Cuboid::new(1.8, 1.15, 0.6)),
            meshes.add(Rectangle::new(1.55, 0.95)),
        )
    };
    world.entity_mut(id).with_children(|tv| {
        tv.spawn((
            Name::new("TV Stand"),
            Mesh3d(stand),
            MeshMaterial3d(body.clone()),
            Transform::from_xyz(0.0, 0.4, 0.0),
        ));
        tv.spawn((
            Name::new("TV Body"),
            Mesh3d(case),
            MeshMaterial3d(body),
            Transform::from_xyz(0.0, 1.4, 0.0),
        ));
        let mut screen = tv.spawn((Name::new("TV Screen"), Mesh3d(screen), Transform::from_xyz(0.0, 1.4, 0.305)));
        match camera {
            Some(name) => screen.insert(CameraFeed(name.to_owned())),
            None => screen.insert(VideoScreen {
                source,
                brightness: 1.2,
                ..default()
            }),
        };
    });
}

/// Despawns the current level and spawns `level`.
pub fn replace_level(world: &mut World, level: &Level) {
    let existing: Vec<Entity> = world
        .query_filtered::<Entity, With<LevelObject>>()
        .iter(world)
        .collect();
    for e in existing {
        if let Ok(entity) = world.get_entity_mut(e) {
            entity.despawn();
        }
    }
    *world.resource_mut::<NosEnvironment>() = (&level.environment).into();
    world.insert_resource(level.world.cleaned());
    world.insert_resource(level.game.clone());
    // What game code switched belonged to the level before.
    world.remove_resource::<BeforeGame>();
    world.remove_resource::<RulesBeforePlay>();
    world.insert_resource(LevelFolders(level.folders.clone()));
    for object in &level.objects {
        spawn_object(world, object);
    }
    // Those attached to an object spawned after them.
    crate::actor::attach_waiting(world);
    world.resource_mut::<BakeCountdown>().0 = Some(3);
    // The old level's bake is dropped: its light can't land on this one.
    if let Some(mut build) = world.get_resource_mut::<LightingBuild>() {
        build.drop_bake();
    }
    world.resource_mut::<CurrentLevel>().generation += 1;
    // Its play begins once its files are read.
    world.get_resource_or_init::<opening::LevelLoading>().start();
    // If this happens while playing, wait for the new level's collision.
    if let Some(mut ready) = world.get_resource_mut::<CollisionReady>() {
        *ready = default();
    }
}

fn light_from_kind(kind: &ObjectKind) -> Option<NosPointLight> {
    match *kind {
        ObjectKind::PointLight { color, intensity, range, mode, length, shadows, fog_glow, fades_evenly, fade_curve, shine, bounce, bulb_size, shadow_offset, shadow_offset_on_slopes, shadows_in_fog, warmth, colour_from_warmth, groups } => {
            let (color, fog_glow, warmth) = (from_srgb3(color), clamp_fog_glow(fog_glow), clamp_warmth(warmth));
            let (fade_curve, shine, bounce) = (clamp_fade_curve(fade_curve), clamp_shine(shine), clamp_bounce(bounce));
            let (bulb_size, shadow_offset) = (clamp_bulb_size(bulb_size), clamp_shadow_offset(shadow_offset, SHADOW_OFFSET));
            let shadow_offset_on_slopes = clamp_shadow_offset_on_slopes(shadow_offset_on_slopes, SHADOW_OFFSET_ON_SLOPES);
            Some(NosPointLight { color, intensity, range, mode, length, angle: None, shadows, fog_glow, fades_evenly, fade_curve, shine, bounce, bulb_size, shadow_offset, shadow_offset_on_slopes, shadows_in_fog, warmth, colour_from_warmth, groups })
        }
        ObjectKind::SpotLight { color, intensity, range, angle, mode, shadows, fog_glow, fades_evenly, fade_curve, shine, bounce, bulb_size, shadow_offset, shadow_offset_on_slopes, shadows_in_fog, warmth, colour_from_warmth, groups } => {
            let (color, angle, fog_glow, warmth) = (from_srgb3(color), Some(angle), clamp_fog_glow(fog_glow), clamp_warmth(warmth));
            let (fade_curve, shine, bounce) = (clamp_fade_curve(fade_curve), clamp_shine(shine), clamp_bounce(bounce));
            let (bulb_size, shadow_offset) = (clamp_bulb_size(bulb_size), clamp_shadow_offset(shadow_offset, SPOT_SHADOW_OFFSET));
            let shadow_offset_on_slopes = clamp_shadow_offset_on_slopes(shadow_offset_on_slopes, SPOT_SHADOW_OFFSET_ON_SLOPES);
            Some(NosPointLight { color, intensity, range, mode, length: 0.0, angle, shadows, fog_glow, fades_evenly, fade_curve, shine, bounce, bulb_size, shadow_offset, shadow_offset_on_slopes, shadows_in_fog, warmth, colour_from_warmth, groups })
        }
        _ => None,
    }
}

fn light_to_kind(light: &NosPointLight, intensity: f32) -> ObjectKind {
    let NosPointLight { range, mode, length, shadows, fog_glow, fades_evenly, fade_curve, shine, bounce, bulb_size, shadow_offset, shadow_offset_on_slopes, shadows_in_fog, warmth, colour_from_warmth, groups, .. } = *light;
    let color = srgb3(light.color);
    match light.angle {
        None => ObjectKind::PointLight { color, intensity, range, mode, length, shadows, fog_glow, fades_evenly, fade_curve, shine, bounce, bulb_size, shadow_offset, shadow_offset_on_slopes, shadows_in_fog, warmth, colour_from_warmth, groups },
        Some(angle) => ObjectKind::SpotLight { color, intensity, range, angle, mode, shadows, fog_glow, fades_evenly, fade_curve, shine, bounce, bulb_size, shadow_offset, shadow_offset_on_slopes, shadows_in_fog, warmth, colour_from_warmth, groups },
    }
}

/// Current state of one level object, or `None` if it isn't one. Its game components'
/// `Entity` fields as Bevy writes an `Entity`, which only this program's world knows:
/// [`object_data_named`] for what's saved or kept apart from the objects.
pub fn object_data(entity: EntityRef) -> Option<LevelObjectData> {
    object_data_with(entity, None)
}

/// [`object_data`] with its game components' `Entity` fields written by their objects'
/// `names` ("" for one that isn't an object of the level), as a level saves them: for a
/// file, undo steps and copies, read back as other objects than these. Bevy: a scene's
/// entities mapped as it's written.
pub fn object_data_named(entity: EntityRef, names: &crate::game_state::ObjectNames) -> Option<LevelObjectData> {
    object_data_with(entity, Some(names))
}

fn object_data_with(entity: EntityRef, names: Option<&crate::game_state::ObjectNames>) -> Option<LevelObjectData> {
    let mut kind = entity.get::<LevelObject>()?.0.clone();
    let mut transform = TransformData::from(&crate::actor::level_place(entity)?);
    let orbit = entity.get::<DemoOrbit>();
    let flicker = entity.get::<DemoFlicker>();

    // Lights may have been edited in the Details panel.
    if let Some(light) = entity.get::<NosPointLight>() {
        // The flicker animates `intensity`; store the steady value.
        let intensity = flicker.map_or(light.intensity, |f| f.base_intensity);
        kind = light_to_kind(light, intensity);
    }
    if let Some(source) = entity.get::<SoundSource>() {
        kind = ObjectKind::Sound(source.clone());
    }
    // Same for orbiting objects: the position is animated.
    if let Some(o) = orbit {
        transform.translation = o.center.to_array();
    }

    // Kept only where it isn't its kind's.
    let casts = !entity.contains::<CastsNoShadow>();
    let casts_shadow = (casts != kind.casts_shadow()).then_some(casts);

    Some(LevelObjectData {
        name: entity
            .get::<Name>()
            .map_or_else(|| "Object".into(), |n| n.as_str().to_owned()),
        folder: entity.get::<Folder>().map(|f| f.0.clone()).unwrap_or_default(),
        transform,
        attach: entity.get::<LevelAttach>().cloned(),
        kind,
        static_geometry: entity.contains::<StaticGeometry>(),
        blob_shadow: entity.get::<BlobShadow>().map(|b| BlobShadowData {
            radius: b.radius,
            opacity: b.opacity,
            max_distance: b.max_distance,
        }),
        orbit: orbit.map(|o| OrbitData {
            center: o.center.to_array(),
            radius: o.radius,
            speed: o.speed,
        }),
        flicker: flicker.is_some(),
        physics: entity.get::<PhysicsProp>().cloned(),
        footsteps: entity.get::<Footsteps>().map(|f| f.0.clone()).unwrap_or_default(),
        animation_states: entity.get::<ModelStates>().map(|f| f.0.clone()).unwrap_or_default(),
        actor: entity.get::<ActorData>().cloned(),
        perception: entity.get::<Perception>().cloned().unwrap_or_default(),
        hidden_in_editor: entity.contains::<HiddenInEditor>(),
        hidden_in_game: entity.contains::<HiddenInGame>(),
        look: entity.get::<Look>().cloned().unwrap_or_default(),
        materials: entity.get::<MaterialSlots>().map(|slots| slots.0.clone()).unwrap_or_default(),
        collision: entity.get::<ObjectCollision>().cloned().unwrap_or_default(),
        no_collision: false,
        affects_navigation: !entity.contains::<AffectsNoNavigation>(),
        navigation_link: entity.contains::<NavigationLink>(),
        locked: entity.contains::<Locked>(),
        casts_shadow,
        light_groups: entity.get::<LightGroups>().copied().unwrap_or_default(),
        copies: entity.get::<CopyChoices>().map(|choices| choices.0.clone()).unwrap_or_default(),
        hide_beyond: entity.get::<HideBeyond>().map(|beyond| beyond.0),
        lightmap_resolution: entity.get::<crate::lightmap::LightmapResolution>().map(|own| own.0),
        tags: entity.get::<Tags>().map(|t| t.0.clone()).unwrap_or_default(),
        volume: entity.get::<CollisionVolume>().cloned(),
        components: components_with_names(entity, names),
        game_components: crate::game_state::game_components_of(entity, names),
    })
}

/// The components of an object as its data keeps them, their game components' `Entity`
/// fields written by their objects' `names` where there are names, as the object's own
/// are ([`object_data_named`]).
fn components_with_names(entity: EntityRef, names: Option<&crate::game_state::ObjectNames>) -> Vec<ObjectComponentData> {
    let mut components = entity.get::<ObjectComponents>().map(|c| c.0.clone()).unwrap_or_default();
    if let Some(names) = names {
        for component in components.iter_mut().filter(|component| !component.game_components.is_empty()) {
            component.game_components = crate::game_state::named_game_components(&component.game_components, names);
        }
    }
    components
}

/// Puts an existing object back to `data` without respawning it, so baked
/// lighting and loaded models survive. Returns false (and does nothing) if
/// the object has to be rebuilt instead.
pub fn apply_object(world: &mut World, id: Entity, data: &LevelObjectData) -> bool {
    let Some(current) = world.get_entity(id).ok().and_then(object_data) else {
        return false;
    };
    let both_lights =
        light_from_kind(&current.kind).is_some() && light_from_kind(&data.kind).is_some();
    let both_sounds =
        matches!((&current.kind, &data.kind), (ObjectKind::Sound(_), ObjectKind::Sound(_)));
    // Other systems follow changes of these: `look`, `render::sky`, `particles`,
    // `render::post_process_volume`, `render::world_light`.
    let follows = matches!(
        (&current.kind, &data.kind),
        (ObjectKind::Primitive { .. }, ObjectKind::Primitive { .. })
            | (ObjectKind::SoundZone(_), ObjectKind::SoundZone(_))
            | (ObjectKind::PostProcessVolume(_), ObjectKind::PostProcessVolume(_))
            | (ObjectKind::BakeBounds(_), ObjectKind::BakeBounds(_))
            | (ObjectKind::NavigationBounds(_), ObjectKind::NavigationBounds(_))
            | (ObjectKind::Sky(_), ObjectKind::Sky(_))
            | (ObjectKind::DirectionalLight(_), ObjectKind::DirectionalLight(_))
            | (ObjectKind::AmbientLight(_), ObjectKind::AmbientLight(_))
            | (ObjectKind::HeightFog(_), ObjectKind::HeightFog(_))
            | (ObjectKind::Clouds(_), ObjectKind::Clouds(_))
            | (ObjectKind::Particles(_), ObjectKind::Particles(_))
            | (ObjectKind::Camera(_), ObjectKind::Camera(_))
            | (ObjectKind::SequencePlayer(_), ObjectKind::SequencePlayer(_))
            | (ObjectKind::Panel(_), ObjectKind::Panel(_))
    );
    let both_tvs = matches!((&current.kind, &data.kind), (ObjectKind::Tv { .. }, ObjectKind::Tv { .. }));
    if !(both_lights || both_sounds || follows || both_tvs || current.kind == data.kind)
        || current.orbit != data.orbit
    {
        return false;
    }

    if current.static_geometry && !data.static_geometry {
        clear_static(world, id);
    }
    if let ObjectKind::Tv { video, camera } = &data.kind {
        if current.kind != data.kind {
            // Not what game code attached to it.
            for part in own_parts(world, id).into_iter().skip(1) {
                if let Ok(part) = world.get_entity_mut(part) {
                    part.despawn();
                }
            }
            world.entity_mut(id).insert(LevelObject(data.kind.clone()));
            build_tv(world, id, video.as_deref(), camera.as_deref());
        }
    }

    let mut entity = world.entity_mut(id);
    entity.insert(Name::new(data.name.clone()));
    if data.static_geometry && !current.static_geometry {
        entity.insert(StaticGeometry);
    }
    if data.blob_shadow != current.blob_shadow {
        match data.blob_shadow {
            Some(b) => entity.insert(BlobShadow::from(b)),
            None => entity.remove::<BlobShadow>(),
        };
    }
    match &data.physics {
        Some(prop) => entity.insert(prop.clone()),
        None => entity.remove::<PhysicsProp>(),
    };
    match &data.actor {
        Some(actor) => entity.insert(actor.clone()),
        None => entity.remove::<ActorData>(),
    };
    if data.volume != current.volume {
        match &data.volume {
            Some(volume) => entity.insert(volume.clone()),
            None => entity.remove::<CollisionVolume>(),
        };
    }
    if let Some(light) = light_from_kind(&data.kind) {
        if data.flicker {
            entity.insert(DemoFlicker { base_intensity: light.intensity });
        } else {
            entity.remove::<DemoFlicker>();
        }
        entity.insert(light);
    }
    if follows && current.kind != data.kind {
        entity.insert(LevelObject(data.kind.clone()));
    }
    if let ObjectKind::Sound(source) = &data.kind {
        entity.insert(source.clone());
    }
    if data.folder.is_empty() {
        entity.remove::<Folder>();
    } else {
        entity.insert(Folder(data.folder.clone()));
    }
    if data.footsteps.is_empty() {
        entity.remove::<Footsteps>();
    } else {
        entity.insert(Footsteps(data.footsteps.clone()));
    }
    if data.animation_states.is_empty() {
        entity.remove::<ModelStates>();
    } else {
        entity.insert(ModelStates(data.animation_states.clone()));
    }
    set_tags(&mut entity, &data.tags);
    if data.look.is_default() {
        entity.remove::<Look>();
    } else if entity.get::<Look>() != Some(&data.look) {
        entity.insert(data.look.clone());
    }
    set_material_slots(&mut entity, &data.materials);
    set_marker(&mut entity, HiddenInEditor, data.hidden_in_editor);
    set_marker(&mut entity, HiddenInGame, data.hidden_in_game);
    set_collision(&mut entity, data);
    set_marker(&mut entity, AffectsNoNavigation, !data.affects_navigation);
    set_marker(&mut entity, NavigationLink, data.navigation_link);
    set_perception(&mut entity, &data.perception);
    set_marker(&mut entity, Locked, data.locked);
    set_marker(&mut entity, CastsNoShadow, !data.casts_shadow());
    set_light_groups(&mut entity, data.light_groups);
    set_distances(&mut entity, data);
    components::set_components(world, id, &data.components);
    if current.game_components != data.game_components {
        crate::game_state::change_game_components(world, id, &data.game_components);
    }
    crate::actor::set_level_attach(world, id, data.attach.as_ref(), Transform::from(&data.transform));
    true
}

/// Snapshot of the current world as a [`Level`]: objects a sequence previewed in the editor
/// moved as they were before it ([`crate::anim::sequence::with_state_restored`]).
pub fn collect_level(world: &mut World, name: &str) -> Level {
    crate::anim::sequence::with_state_restored(world, |world| collect_level_as_it_is(world, name))
}

fn collect_level_as_it_is(world: &mut World, name: &str) -> Level {
    let environment = EnvironmentData::from(world.resource::<NosEnvironment>());
    Level {
        name: name.into(),
        environment,
        world: world.get_resource::<WorldRules>().copied().unwrap_or_default(),
        game: world.get_resource::<GameClasses>().cloned().unwrap_or_default(),
        folders: world.get_resource::<LevelFolders>().cloned().unwrap_or_default().0,
        objects: level_objects(world),
    }
}

/// The level's objects as [`collect_level`] has them, in their order: their game
/// components' `Entity` fields by their objects' names ([`object_data_named`]).
pub fn level_objects(world: &mut World) -> Vec<LevelObjectData> {
    let names = crate::game_state::ObjectNames::of_level(world);
    in_list_order(world).into_iter().filter_map(|id| object_data_named(world.entity(id), &names)).collect()
}

/// The entities of [`level_objects`], in its order: the n-th is the n-th object it gives
/// (as [`checks::LevelProblem::object_at`] names one).
pub fn level_object_entities(world: &mut World) -> Vec<Entity> {
    in_list_order(world).into_iter().filter(|id| object_data(world.entity(*id)).is_some()).collect()
}

/// The level's objects as saved ([`InLevel`]), in the Scene's order.
fn in_list_order(world: &mut World) -> Vec<Entity> {
    let mut ids: Vec<(Option<ListOrder>, Entity)> = world
        .query_filtered::<(Option<&ListOrder>, Entity), InLevel>()
        .iter(world)
        .map(|(order, id)| (order.copied(), id))
        .collect();
    ids.sort();
    ids.into_iter().map(|(_, id)| id).collect()
}

fn level_name_from_path(path: &Path) -> String {
    let file = path.file_name().and_then(|f| f.to_str()).unwrap_or("Level");
    file.strip_suffix(&format!(".{LEVEL_EXTENSION}"))
        .unwrap_or(file)
        .to_owned()
}

fn handle_level_commands(world: &mut World) {
    let commands: Vec<LevelCommand> = world
        .resource_mut::<Events<LevelCommand>>()
        .drain()
        .collect();

    let playing = world.get_resource::<State<EngineMode>>().is_some_and(|s| *s.get() == EngineMode::Playing);
    for command in commands {
        match command {
            // It would save where things were pushed to, and what the game changed.
            LevelCommand::Save(path) if playing => {
                error!("Save failed: {} isn't saved while playing", path.display());
                world.resource_mut::<CurrentLevel>().message = Some("Save failed: stop playing first".into());
            }
            LevelCommand::Save(path) => {
                let name = level_name_from_path(&path);
                let level = collect_level(world, &name);
                let count = level.objects.len();
                let result = level.save(&path);
                let mut current = world.resource_mut::<CurrentLevel>();
                current.message = Some(match result {
                    Ok(()) => {
                        current.name = name;
                        current.path = Some(path.clone());
                        current.saves += 1;
                        info!("Saved {count} objects to {}", path.display());
                        format!("Saved {count} objects")
                    }
                    Err(e) => {
                        error!("Save failed: {e}");
                        format!("Save failed: {e}")
                    }
                });
            }
            LevelCommand::Load(path) => match Level::load(&path) {
                Ok(level) => {
                    replace_level(world, &level);
                    let mut current = world.resource_mut::<CurrentLevel>();
                    current.name = level_name_from_path(&path);
                    current.path = Some(path.clone());
                    current.message = Some(format!("Loaded {} objects", level.objects.len()));
                    info!("Loaded {}", path.display());
                }
                Err(e) => {
                    error!("Load failed: {e}");
                    world.resource_mut::<CurrentLevel>().message = Some(format!("Load failed: {e}"));
                }
            },
            LevelCommand::Replace(level) => {
                replace_level(world, &level);
                let mut current = world.resource_mut::<CurrentLevel>();
                current.name = level.name.clone();
                current.path = None;
                current.message = None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_game_starts_in_the_level_asked_for_else_the_projects() {
        let project = crate::project::ProjectSettings::from_ron("(levels: (start_level: \"levels/Hall.level.ron\"))").unwrap();
        let args = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let hall = crate::asset_root().join("levels/Hall.level.ron");
        assert_eq!(super::level_to_start(&project, &args(&["game"])), Some(hall));
        let other = super::level_to_start(&project, &args(&["game", "--level", "x/Other.level.ron"]));
        assert_eq!(other, Some(std::path::PathBuf::from("x/Other.level.ron")), "the command line first");
        let none = crate::project::ProjectSettings::default();
        assert_eq!(super::level_to_start(&none, &args(&["game", "--level"])), None, "nothing set, nothing asked");
    }

    use super::*;
    use crate::{demo::demo_level, render::screen_effect::ScreenEffect};

    #[test]
    fn a_playing_level_isnt_saved() {
        let file = std::env::temp_dir().join(format!("nos_save_{}.level.ron", std::process::id()));
        let _ = std::fs::remove_file(&file);
        let mut app = crate::testing::test_app_with(60.0, LevelPlugin);
        spawn_object(app.world_mut(), &LevelObjectData::new("Lamp", Transform::IDENTITY, ObjectKind::Empty));
        app.update();
        app.world_mut().send_event(LevelCommand::Save(file.clone()));
        app.update();
        let current = app.world().resource::<CurrentLevel>();
        assert!(!file.exists() && current.saves == 0 && current.path.is_none());
        assert_eq!(current.message.as_deref(), Some("Save failed: stop playing first"));

        crate::testing::stop(&mut app);
        app.world_mut().send_event(LevelCommand::Save(file.clone()));
        app.update();
        assert!(file.exists() && app.world().resource::<CurrentLevel>().saves == 1);
        let _ = std::fs::remove_file(&file);
    }

    #[test]
    fn post_process_materials_shaders_are_asset_paths() {
        let effects = |names: &[&str]| names.iter().map(|n| ScreenEffect { shader: (*n).into(), ..default() }).collect::<Vec<_>>();
        let camera = ObjectKind::Camera(SecurityCamera { effects: effects(&["Shaders/Tape.wgsl", ""]), ..default() });
        let volume = ObjectKind::PostProcessVolume(PostProcessVolume { effects: effects(&["Shaders/Grey.wgsl"]), ..default() });
        let mut camera = LevelObjectData::new("Cam", Transform::IDENTITY, camera);
        let mut volume = LevelObjectData::new("Volume", Transform::IDENTITY, volume);
        let paths = |data: &mut LevelObjectData| data.asset_paths_mut().into_iter().map(|p| p.clone()).collect::<Vec<_>>();
        assert_eq!(paths(&mut camera), ["Shaders/Tape.wgsl", "", "", ""], "its shaders, then footsteps and Animation States");
        assert_eq!(paths(&mut volume), ["Shaders/Grey.wgsl", "", ""]);

        // Rewritten through them, as a move in the Content Browser does.
        for path in volume.asset_paths_mut() {
            if let Some(rest) = path.strip_prefix("Shaders/") {
                *path = format!("Looks/{rest}");
            }
        }
        let ObjectKind::PostProcessVolume(moved) = &volume.kind else { unreachable!() };
        assert_eq!(moved.effects[0].shader, "Looks/Grey.wgsl");
        let mut model = ObjectKind::Model { path: "Meshes/a.glb".into(), animated: false, autoplay: None };
        assert_eq!(model.asset_paths_mut().into_iter().map(|p| p.clone()).collect::<Vec<_>>(), ["Meshes/a.glb"], "others: their one file");
    }

    #[test]
    fn demo_level_round_trips_through_ron() {
        let level = demo_level();
        let text = ron::ser::to_string_pretty(&level, Default::default()).unwrap();
        let back: Level = ron::from_str(&text).unwrap();
        assert_eq!(back.objects.len(), level.objects.len());
        for (a, b) in level.objects.iter().zip(&back.objects) {
            assert_eq!(a.name, b.name);
            assert_eq!(a.kind, b.kind);
            assert_eq!(a.static_geometry, b.static_geometry);
            assert_eq!(a.transform.translation, b.transform.translation);
        }
    }

    /// A rotation written by hand to a few digits is kept as written; read, saved and
    /// read again, the same bits. One far from unit length is made so, then kept.
    #[test]
    fn a_saved_rotation_reads_back_the_same() {
        let read = |rotation: [f32; 4]| Transform::from(&TransformData { translation: [0.0; 3], rotation, scale: [1.0; 3] }).rotation;
        for written in [[0.0, -0.70711, 0.0, 0.70711], [-0.30703, -0.11619, -0.037797, 0.943824], [-0.70711, 0.0, 0.0, 0.70711], [0.0, 0.0, 0.0, 1.0]] {
            let first = read(written);
            assert_eq!(first.to_array(), written, "kept as written");
            assert_eq!(read(first.to_array()).to_array(), written);
        }
        // Normalized once, as before; that one is then kept.
        let far = read([0.0, 2.0, 0.0, 2.0]);
        assert!(far.is_normalized() && far.abs_diff_eq(Quat::from_rotation_y(std::f32::consts::FRAC_PI_2), 1e-6), "{far}");
        assert_eq!(read(far.to_array()), far);
        let turned = Quat::from_euler(EulerRot::YXZ, 0.3, -0.7, 0.2);
        assert_eq!(read(turned.to_array()), turned, "one the editor turned");
    }

    #[test]
    fn older_level_files_with_widget_files_still_load() {
        // Before roadmap item 16 part 5, World Settings listed screen widgets, a
        // Panel could show a widget file and a camera one over its picture: all
        // skipped now, the rest read as it was.
        let old = r#"(
            name: "Old",
            environment: (
                ambient_color: (0.1, 0.2, 0.3), ambient_intensity: 0.5,
                sun_direction: (0.0, -1.0, 0.0), sun_color: (1.0, 1.0, 1.0), sun_intensity: 1.0,
                fog_enabled: false, fog_color: (0.0, 0.0, 0.0), fog_start: 1.0, fog_end: 2.0,
                color_levels: 31.0, dither: true,
                screen_widgets: ["widgets/hud.widget.ron"],
            ),
            objects: [
                (name: "Sign", transform: (translation: (1.0, 0.0, 0.0), rotation: (0.0, 0.0, 0.0, 1.0), scale: (1.0, 1.0, 1.0)),
                 kind: Widget((path: "widgets/notice.widget.ron", lines: 120))),
                (name: "Cam", transform: (translation: (0.0, 2.0, 0.0), rotation: (0.0, 0.0, 0.0, 1.0), scale: (1.0, 1.0, 1.0)),
                 kind: Camera((width: 160, widget: Some("widgets/cctv.widget.ron")))),
            ],
        )"#;
        let path = std::env::temp_dir().join(format!("old-widgets-{}.level.ron", std::process::id()));
        std::fs::write(&path, old).unwrap();
        let level = Level::load(&path);
        let _ = std::fs::remove_file(&path);
        let mut level = level.unwrap();
        assert_eq!(crate::render::world_light::environment_of(&level).ambient_intensity, 0.5);
        assert!(crate::render::world_light::environment_of(&level).dither, "the engine's own, made into nothing");
        // Its sun and ambient light, made into objects first in the list.
        let names: Vec<_> = level.objects.drain(..2).map(|o| o.name).collect();
        assert_eq!(names, ["Directional Light", "Ambient Light"]);
        let panel = crate::widget::PlacedWidget { lines: 120, ..default() };
        assert_eq!(level.objects[0].kind, ObjectKind::Panel(panel));
        assert_eq!(level.objects[0].transform.translation, [1.0, 0.0, 0.0]);
        let camera = crate::cctv::SecurityCamera { width: 160, ..default() };
        assert_eq!(level.objects[1].kind, ObjectKind::Camera(camera));
        let saved = ron::to_string(&level).unwrap();
        assert!(!saved.contains("widget.ron"), "saved again without them: {saved}");
    }

    #[test]
    fn hidden_in_the_editor_or_in_the_game() {
        let mut app = crate::testing::test_app_with(60.0, |app: &mut App| {
            app.add_systems(Update, show_or_hide);
        });
        let cube = crate::testing::solid(Shape::Cuboid { size: [1.0; 3] }, Transform::IDENTITY);
        let editor = spawn_object(app.world_mut(), &LevelObjectData { hidden_in_editor: true, ..cube.clone() });
        let game = spawn_object(app.world_mut(), &LevelObjectData { hidden_in_game: true, ..cube });
        let hidden = |app: &App| [editor, game].map(|id| app.world().get::<Visibility>(id) == Some(&Visibility::Hidden));
        app.update();
        app.update();
        assert_eq!(hidden(&app), [false, true], "playing");
        crate::testing::stop(&mut app);
        app.update();
        assert_eq!(hidden(&app), [true, false], "editing");
    }

    #[test]
    fn a_tv_changed_while_playing_keeps_whats_attached_to_it() {
        let mut app = crate::testing::test_app(60.0);
        let tv = |camera: Option<&str>| {
            LevelObjectData::new("TV", Transform::IDENTITY, ObjectKind::Tv { video: None, camera: camera.map(str::to_owned) })
        };
        let before = tv(None);
        let set = spawn_object(app.world_mut(), &before);
        let vase = spawn_object(app.world_mut(), &crate::testing::solid(Shape::Cuboid { size: [0.2; 3] }, Transform::from_xyz(0.0, 2.1, 0.0)));
        app.update();
        app.update();
        let rules = crate::actor::AttachRules::KEEP_PLACE;
        assert!(crate::actor::ActorContext { ecs: app.world_mut(), entity: set }.transform().attach_to(vase, set, "", default(), rules));
        assert!(apply_object(app.world_mut(), set, &tv(Some("Hall"))));
        app.update();
        let feeds = app.world_mut().query::<&CameraFeed>().iter(app.world()).count();
        assert_eq!((feeds, app.world().get::<Children>(set).unwrap().len()), (1, 4), "its three parts made anew, and the vase");
        assert_eq!(app.world().get::<GlobalTransform>(vase).unwrap().translation(), Vec3::new(0.0, 2.1, 0.0));
        crate::testing::stop(&mut app);
        assert!(app.world().get::<ChildOf>(vase).is_none() && app.world().get::<LevelObject>(vase).is_some());
        assert_eq!(object_data(app.world().entity(set)).unwrap().kind, before.kind);
        assert_eq!(app.world().get::<Children>(set).unwrap().len(), 3);
    }

    #[test]
    fn what_the_game_hides_is_back_on_stop() {
        let mut app = crate::testing::test_app_with(60.0, |app: &mut App| {
            app.add_systems(Update, show_or_hide);
        });
        let cube = crate::testing::solid(Shape::Cuboid { size: [1.0; 3] }, Transform::IDENTITY);
        let shown = spawn_object(app.world_mut(), &cube);
        let hidden = spawn_object(app.world_mut(), &LevelObjectData { hidden_in_game: true, ..cube.clone() });
        let on_it = spawn_object(app.world_mut(), &cube);
        let part = app.world_mut().spawn((Transform::default(), Visibility::default(), ChildOf(shown))).id();
        app.update();
        app.update();
        let mut ctx = crate::actor::ActorContext { ecs: app.world_mut(), entity: shown };
        ctx.transform().attach(on_it, hidden, Transform::IDENTITY);
        ctx.rendering().set_visible(shown, false, true);
        ctx.rendering().set_visible(hidden, true, true);
        ctx.rendering().set_visible(part, false, true);
        let is = |app: &mut App| {
            app.update();
            app.update();
            [shown, hidden, on_it, part].map(|e| app.world().get::<InheritedVisibility>(e).unwrap().get())
        };
        assert_eq!(is(&mut app), [false, true, true, false]);
        let mut ctx = crate::actor::ActorContext { ecs: app.world_mut(), entity: shown };
        ctx.rendering().set_visible(shown, true, true);
        ctx.rendering().set_visible(hidden, false, false);
        assert!(!ctx.rendering().is_visible(part), "by itself");
        assert_eq!(is(&mut app), [true, false, true, false]);
        crate::testing::stop(&mut app);
        assert_eq!(is(&mut app), [true; 4], "editing");
        let data = |e: Entity| object_data(app.world().entity(e)).unwrap().hidden_in_game;
        assert_eq!([shown, hidden, on_it].map(data), [false, true, false]);
    }

    #[test]
    fn tags_match_themselves_and_the_ones_under_them() {
        let tags = Tags(vec!["Item.Key.Red".into(), "Door".into()]);
        for yes in ["Door", "Item", "Item.Key", "Item.Key.Red", " Door "] {
            assert!(tags.has(yes), "{yes}");
        }
        for no in ["", "Doo", "Item.Ke", "Item.Keypad", "Item.Key.Red.Big", "door"] {
            assert!(!tags.has(no), "{no}");
        }
        let messy = [" Door", "", "Door", ".Pickup.", "  "].map(String::from);
        assert_eq!(clean_tags(&messy), ["Door", "Pickup"]);
    }

    #[test]
    fn tags_are_saved_and_put_back() {
        let mut cube = crate::testing::solid(Shape::Cuboid { size: [1.0; 3] }, Transform::IDENTITY);
        // Written before objects had tags.
        let text = ron::ser::to_string(&cube).unwrap();
        assert!(!text.contains("tags"), "no tags, nothing written");
        assert!(ron::from_str::<LevelObjectData>(&text).unwrap().tags.is_empty());

        cube.tags = vec!["Pickup".into(), "Item.Key.Red".into()];
        let back: LevelObjectData = ron::from_str(&ron::ser::to_string(&cube).unwrap()).unwrap();
        assert_eq!(back.tags, cube.tags);

        let mut app = crate::testing::test_app(60.0);
        let id = spawn_object(app.world_mut(), &cube);
        assert_eq!(object_data(app.world().entity(id)).unwrap().tags, cube.tags);
        let changed = LevelObjectData { tags: vec!["Door".into(), " Door".into()], ..cube.clone() };
        assert!(apply_object(app.world_mut(), id, &changed));
        assert_eq!(app.world().get::<Tags>(id), Some(&Tags(vec!["Door".into(), "Door".into()])), "trimmed, both kept");
        // An empty one (Details' +) stays where it is, and matches nothing.
        let added = LevelObjectData { tags: vec!["Door".into(), String::new(), "Door".into()], ..cube.clone() };
        assert!(apply_object(app.world_mut(), id, &added));
        assert_eq!(object_data(app.world().entity(id)).unwrap().tags, added.tags);
        assert!(!app.world().get::<Tags>(id).unwrap().has(""));
        assert!(apply_object(app.world_mut(), id, &LevelObjectData { tags: Vec::new(), ..cube }));
        assert!(app.world().get::<Tags>(id).is_none());
    }

    #[test]
    fn shapes_have_the_size_they_say() {
        let size = [2.0, 3.0, 1.0];
        let shapes = [
            (Shape::Cuboid { size }, Vec3::from(size)),
            (Shape::Cone { radius: 0.5, height: 2.0 }, Vec3::new(1.0, 2.0, 1.0)),
            (Shape::Ramp { size }, size.into()),
            (Shape::Stairs { size, steps: 5 }, size.into()),
            (Shape::Torus { radius: 1.0, thickness: 0.5 }, Vec3::new(2.5, 0.5, 2.5)),
            (Shape::Pipe { radius: 0.5, thickness: 0.1, height: 2.0 }, Vec3::new(1.0, 2.0, 1.0)),
            (Shape::WallWithHole { size, hole: [1.0, 2.0], sill: 0.0 }, size.into()),
            (Shape::WallWithHole { size, hole: [9.0, 1.0], sill: 1.0 }, size.into()),
            (Shape::WallWithHole { size, hole: [0.0, 0.0], sill: 0.0 }, size.into()),
        ];
        for (shape, expected) in shapes {
            let mesh = shape.mesh();
            let points = |id| match mesh.attribute(id) {
                Some(VertexAttributeValues::Float32x3(p)) => p.iter().map(|p| Vec3::from(*p)).collect::<Vec<_>>(),
                _ => panic!("{shape:?}"),
            };
            let (places, normals) = (points(Mesh::ATTRIBUTE_POSITION), points(Mesh::ATTRIBUTE_NORMAL));
            let low = places.iter().copied().reduce(Vec3::min).unwrap();
            let high = places.iter().copied().reduce(Vec3::max).unwrap();
            assert!((high - low - expected).length() < 0.06, "{shape:?} {}", high - low);
            // Every triangle faces the way its corners say.
            let indices: Vec<usize> = mesh.indices().unwrap().iter().collect();
            for t in indices.chunks(3) {
                let [a, b, c] = [places[t[0]], places[t[1]], places[t[2]]];
                let facing = (b - a).cross(c - a).normalize_or_zero();
                let normal = normals[t[0]] + normals[t[1]] + normals[t[2]];
                assert!(facing == Vec3::ZERO || facing.dot(normal) > 0.0, "{shape:?} {facing} {normal}");
            }
        }
    }

    #[test]
    fn an_objects_light_groups_are_saved_only_when_set() {
        let cube = LevelObjectData::new("Cube", Transform::IDENTITY, ObjectKind::Empty);
        let written = ron::to_string(&cube).unwrap();
        assert!(!written.contains("light_groups"), "{written}");
        assert_eq!(ron::from_str::<LevelObjectData>(&written).unwrap(), cube);
        let other = LevelObjectData { light_groups: LightGroups::new(false, true, true), ..cube.clone() };
        let written = ron::to_string(&other).unwrap();
        assert!(written.contains("light_groups:[2,3]"), "{written}");
        assert_eq!(ron::from_str::<LevelObjectData>(&written).unwrap(), other);

        let mut world = World::new();
        let entity = spawn_object(&mut world, &other);
        assert_eq!(world.get::<LightGroups>(entity), Some(&other.light_groups));
        assert_eq!(object_data(world.entity(entity)).unwrap(), other);
        assert!(apply_object(&mut world, entity, &cube), "as before it was set");
        assert_eq!(world.get::<LightGroups>(entity), None);
        assert_eq!(object_data(world.entity(entity)).unwrap(), cube);
    }

    #[test]
    fn lights_keep_their_settings() {
        // Written before lights had a length and a shadow switch.
        let old = "PointLight(color: (1.0, 1.0, 1.0), intensity: 1.0, range: 5.0, mode: Baked)";
        let mut kind: ObjectKind = ron::from_str(old).unwrap();
        let written = ron::to_string(&kind).unwrap();
        for unset in ["fog_glow", "fades_evenly", "fade_curve", "shine", "bounce", "bulb_size", "shadow_offset", "shadows_in_fog", "warmth", "colour_from_warmth", "groups"] {
            assert!(!written.contains(unset), "written only when set: {written}");
        }
        let ObjectKind::PointLight { length, shadows, fog_glow, fades_evenly, fade_curve, shine, bounce, bulb_size, shadow_offset, shadow_offset_on_slopes, shadows_in_fog, warmth, colour_from_warmth, groups, .. } = &mut kind else {
            panic!("{kind:?}");
        };
        assert_eq!((*length, *shadows, *fog_glow, *fades_evenly), (0.0, true, 1.0, false));
        assert_eq!((*warmth, *colour_from_warmth), (WHITE_WARMTH, false), "white, and its own colour");
        assert_eq!((*fade_curve, *shine, *bounce), (FADE_CURVE, 1.0, 1.0), "as every light");
        assert_eq!((*bulb_size, *shadow_offset, *shadow_offset_on_slopes, *shadows_in_fog), (0.0, SHADOW_OFFSET, SHADOW_OFFSET_ON_SLOPES, true));
        assert_eq!(*groups, LightGroups::new(true, false, false));
        *groups = LightGroups::new(true, false, true);
        (*fade_curve, *shine, *bounce) = (8.0, 0.25, 3.0);
        (*bulb_size, *shadow_offset, *shadow_offset_on_slopes, *shadows_in_fog) = (0.1, 0.02, 2.5, false);
        (*length, *shadows, *fog_glow, *fades_evenly, *warmth, *colour_from_warmth) = (2.0, false, 0.5, true, 2700.0, true);
        let written = ron::to_string(&kind).unwrap();
        assert!(written.contains("fog_glow:0.5") && written.contains("fade_curve:8.0") && written.contains("shine:0.25") && written.contains("bounce:3.0"), "{written}");
        for set in ["bulb_size:0.1", "shadow_offset:0.02", "shadow_offset_on_slopes:2.5", "shadows_in_fog:false", "groups:[1,3]"] {
            assert!(written.contains(set), "{set}: {written}");
        }
        assert!(written.contains("warmth:2700.0") && written.contains("colour_from_warmth:true"), "{written}");

        let spot = "SpotLight(color: (0.0, 0.0, 1.0), intensity: 2.0, range: 5.0, angle: 30.0, mode: Dynamic)";
        let placed = light_from_kind(&ron::from_str(spot).unwrap()).unwrap();
        assert_eq!((placed.shadow_offset, placed.shadow_offset_on_slopes), (SPOT_SHADOW_OFFSET, SPOT_SHADOW_OFFSET_ON_SLOPES), "a spot light's own");
        let written = ron::to_string(&ron::from_str::<ObjectKind>(spot).unwrap()).unwrap();
        assert!(!written.contains("shadow_offset") && !written.contains("bulb_size") && !written.contains("in_fog"), "{written}");
        for kind in [kind, ron::from_str(spot).unwrap()] {
            let mut world = World::new();
            let id = world.spawn(light_from_kind(&kind).unwrap()).id();
            let light = world.get::<NosPointLight>(id).unwrap();
            assert_eq!(light_to_kind(light, light.intensity), kind);
        }
    }

    #[test]
    fn objects_cast_shadows_unless_set_not_to_the_player_by_default() {
        let mut app = crate::testing::test_app(60.0);
        let player = spawn_object(app.world_mut(), &LevelObjectData::new("Player", Transform::IDENTITY, ObjectKind::Player));
        let guard = spawn_object(app.world_mut(), &LevelObjectData::new("Guard", Transform::IDENTITY, ObjectKind::Mannequin));
        let plant = LevelObjectData { casts_shadow: Some(false), ..crate::testing::floor() };
        let plant = spawn_object(app.world_mut(), &plant);
        let casts = |app: &App, e: Entity| !app.world().entity(e).contains::<CastsNoShadow>();
        assert!(!casts(&app, player), "the view and a flashlight are inside its body");
        assert!(casts(&app, guard), "anyone else's casts one");
        assert!(!casts(&app, plant), "set in the level");

        // Read back as set: only where it isn't the kind's own.
        let data = |app: &App, e: Entity| object_data(app.world().entity(e)).unwrap();
        assert_eq!((data(&app, player).casts_shadow, data(&app, guard).casts_shadow), (None, None));
        assert_eq!(data(&app, plant).casts_shadow, Some(false));
        assert!(!ron::to_string(&data(&app, guard)).unwrap().contains("casts_shadow"), "not written when as its kind");

        // Changed in Properties (or put back after play).
        let mine = LevelObjectData { casts_shadow: Some(true), ..data(&app, player) };
        assert!(apply_object(app.world_mut(), player, &mine));
        assert!(casts(&app, player) && data(&app, player).casts_shadow == Some(true));
        let back = LevelObjectData { casts_shadow: None, ..data(&app, plant) };
        assert!(apply_object(app.world_mut(), plant, &back));
        assert!(casts(&app, plant));
    }

    #[test]
    fn a_level_keeps_its_own_lighting_method() {
        // Written before levels had one: the project's.
        let old = "(color_levels: 31.0, dither: true)";
        let data: EnvironmentData = ron::from_str(old).unwrap();
        assert_eq!(data.lighting_method, None);
        assert!(!ron::to_string(&data).unwrap().contains("lighting_method"), "not written when it follows the project");

        let own = EnvironmentData { lighting_method: Some(LightingMethod::PerPixel), color_levels: None, dither: None, ..data };
        let env = NosEnvironment::from(&own);
        assert_eq!(env.lighting_method, Some(LightingMethod::PerPixel));
        assert_eq!((env.sun_intensity, env.ambient_intensity, env.fog_enabled), (0.0, 0.0, false), "no sun, ambient light or fog of its own");
        assert_eq!((env.color_levels, env.dither), (31.0, true), "the engine's colour levels until an Effect Volume gives others");
        let text = ron::to_string(&EnvironmentData::from(&env)).unwrap();
        assert_eq!(ron::from_str::<EnvironmentData>(&text).unwrap(), own, "{text}");
        assert!(!text.contains("sun") && !text.contains("ambient") && !text.contains("fog"), "the objects': {text}");
        assert!(!text.contains("color_levels") && !text.contains("dither") && !text.contains("picture"), "the Effect Volumes': {text}");
    }

    /// A file from before the level's picture was in Effect Volumes: its
    /// colour levels, dither and picture settings go into one set to
    /// Everywhere, under every other volume, so it looks as it did.
    #[test]
    fn an_older_levels_picture_becomes_an_effect_volume_everywhere() {
        let file = |environment: &str| {
            format!(
                "(name: \"Old\", environment: ({environment}), objects: [\
                 (name: \"Hall\", transform: (translation: (0.0, 1.0, 0.0), rotation: (0.0, 0.0, 0.0, 1.0), scale: (1.0, 1.0, 1.0)), \
                  kind: PostProcessVolume((priority: -2.0, picture: (exposure: Some(2.0))))), \
                 (name: \"Sky\", transform: (translation: (0.0, 0.0, 0.0), rotation: (0.0, 0.0, 0.0, 1.0), scale: (1.0, 1.0, 1.0)), \
                  kind: PostProcessVolume((unbound: true, priority: 3.0)))])"
            )
        };
        // The engine's own: nothing made.
        let level = Level::from_ron(&file("color_levels: 31.0, dither: true")).unwrap();
        assert_eq!(level.objects.len(), 2);

        let level = Level::from_ron(&file("color_levels: 15.0, dither: false, picture: (exposure: Some(0.5), volumetric_fog: Some(0.08))")).unwrap();
        let names: Vec<_> = level.objects.iter().map(|o| o.name.as_str()).collect();
        assert_eq!(names, ["Effect Volume", "Hall", "Sky"], "first in the list");
        let ObjectKind::PostProcessVolume(volume) = &level.objects[0].kind else { panic!() };
        let picture = PictureSettings { exposure: Some(0.5), volumetric_fog: Some(0.08), color_levels: Some(15.0), dither: Some(false), ..default() };
        assert_eq!(*volume, PostProcessVolume { unbound: true, priority: -2.0, picture, ..default() }, "everywhere, under the others");
        // Blended first, as the level's settings were: the hall's exposure over it.
        let volumes: Vec<&PostProcessVolume> = level.objects.iter().filter_map(|o| match &o.kind { ObjectKind::PostProcessVolume(v) => Some(v), _ => None }).collect();
        let shown = crate::render::picture::final_picture(volumes.iter().map(|v| (*v, 1.0)), &default(), false);
        assert_eq!((shown.exposure, shown.volumetric_fog), (2.0, 0.08));
        let env = crate::render::world_light::environment_of(&level);
        assert_eq!((env.color_levels, env.dither), (15.0, false));

        // Saved as an object from then on, made once.
        let text = ron::to_string(&level).unwrap();
        assert!(!text.contains("environment:(color_levels") && text.contains("color_levels:Some(15.0)"), "{text}");
        assert_eq!(format!("{:?}", Level::from_ron(&text).unwrap()), format!("{level:?}"), "read back as it was saved");

        // Only what isn't the engine's own; colour levels kept whole and in range.
        let level = Level::from_ron(&file("color_levels: 900.0")).unwrap();
        let ObjectKind::PostProcessVolume(volume) = &level.objects[0].kind else { panic!() };
        assert_eq!(volume.picture, PictureSettings { color_levels: Some(255.0), ..default() });
        let level = Level::from_ron(&file("dither: false")).unwrap();
        let ObjectKind::PostProcessVolume(volume) = &level.objects[0].kind else { panic!() };
        assert_eq!(volume.picture, PictureSettings { dither: Some(false), ..default() });
        assert_eq!(volume.priority, -2.0);
        let without_others = Level::from_ron("(name: \"Old\", environment: (dither: false), objects: [])").unwrap();
        let ObjectKind::PostProcessVolume(volume) = &without_others.objects[0].kind else { panic!() };
        assert_eq!(volume.priority, 0.0, "Unreal's own");
    }

    /// A file from before the sun, ambient light and fog were objects: they're
    /// made into them, first in the list, and saved as objects from then on.
    #[test]
    fn an_older_levels_sun_ambient_light_and_fog_become_objects() {
        use crate::render::world_light::environment_of;
        let old = "(name: \"Old\", environment: (ambient_color: (0.4, 0.5, 0.6), ambient_intensity: 0.2, \
                   sun_direction: (0.0, -1.0, 0.0), sun_color: (1.0, 0.5, 0.25), sun_intensity: 2.0, sun_shadows: false, \
                   sun_fog_glow: 4.0, fog_enabled: true, fog_color: (0.1, 0.2, 0.3), fog_start: 5.0, fog_end: 20.0, \
                   color_levels: 15.0, dither: false), objects: [(name: \"Box\", transform: (translation: (0.0, 0.0, 0.0), \
                   rotation: (0.0, 0.0, 0.0, 1.0), scale: (1.0, 1.0, 1.0)), kind: Empty)])";
        let level = Level::from_ron(old).unwrap();
        let names: Vec<_> = level.objects.iter().map(|o| o.name.as_str()).collect();
        assert_eq!(names, ["Directional Light", "Ambient Light", "Height Fog", "Effect Volume", "Box"]);
        let ObjectKind::DirectionalLight(sun) = level.objects[0].kind else { panic!() };
        assert_eq!(sun, NosDirectionalLight { color: [1.0, 0.5, 0.25], intensity: 2.0, shadows: false, fog_glow: 4.0, ..default() });
        let ObjectKind::HeightFog(fog) = level.objects[2].kind else { panic!() };
        assert_eq!((fog.color, fog.start, fog.end, fog.thinning, fog.strength), ([0.1, 0.2, 0.3], 5.0, 20.0, 0.0, 1.0), "as it was");
        let env = environment_of(&level);
        assert!(env.sun_direction.distance(Vec3::NEG_Y) < 1e-5, "from where it shone: {}", env.sun_direction);
        assert_eq!((env.sun_intensity, env.sun_shadows, env.sun_fog_glow, env.ambient_intensity), (2.0, false, 4.0, 0.2));
        assert_eq!((env.fog_enabled, env.fog_start, env.fog_end, env.color_levels, env.dither), (true, 5.0, 20.0, 15.0, false));
        let text = ron::to_string(&level).unwrap();
        assert!(!text.contains("sun_intensity") && text.contains("DirectionalLight"), "{text}");
        assert_eq!(Level::from_ron(&text).unwrap().objects.len(), 5, "made once");

        // A sun that gave no light, no ambient light and fog off: its fog's colour
        // still the background (and a Sky's haze), kept by a fog that hides nothing.
        let dark = old.replace("sun_intensity: 2.0", "sun_intensity: 0.0").replace("ambient_intensity: 0.2", "ambient_intensity: 0.0");
        let dark = dark.replace("fog_enabled: true", "fog_enabled: false");
        let level = Level::from_ron(&dark).unwrap();
        let names: Vec<_> = level.objects.iter().map(|o| o.name.as_str()).collect();
        assert_eq!(names, ["Height Fog", "Effect Volume", "Box"]);
        let ObjectKind::HeightFog(fog) = level.objects[0].kind else { panic!() };
        assert_eq!((fog.color, fog.strength), ([0.1, 0.2, 0.3], 0.0));
        let env = environment_of(&level);
        assert_eq!(env.fog_color.to_srgba().to_f32_array_no_alpha().map(|c| (c * 100.0).round()), [10.0, 20.0, 30.0], "the background");
        assert!(!crate::render::fog_shown(&env, None, None), "no fog drawn");
        // Black too: nothing made.
        let level = Level::from_ron(&dark.replace("fog_color: (0.1, 0.2, 0.3)", "fog_color: (0.0, 0.0, 0.0)")).unwrap();
        assert_eq!(level.objects.len(), 2, "only its colour levels' Effect Volume");
        // A new level has the engine's own.
        let new = Level::empty("New");
        let kinds = new.objects.iter().take(3).map(|o| std::mem::discriminant(&o.kind)).collect::<Vec<_>>();
        let lights = [ObjectKind::DirectionalLight(default()), ObjectKind::AmbientLight(default()), ObjectKind::HeightFog(default())];
        assert_eq!(kinds, lights.iter().map(std::mem::discriminant).collect::<Vec<_>>());
        let env = environment_of(&new);
        let usual = NosEnvironment::default();
        assert!(env.sun_direction.distance(usual.sun_direction.normalize()) < 1e-5);
        assert_eq!((env.sun_intensity, env.ambient_intensity, env.fog_end), (usual.sun_intensity, usual.ambient_intensity, usual.fog_end));
    }

    #[test]
    fn a_skys_time_of_day_is_saved_only_when_set() {
        // As in files from before there was a time.
        let old = "Sky((top: (0.2, 0.4, 0.7), stars: 0.0, disc_height: 50.0))";
        let kind: ObjectKind = ron::from_str(old).unwrap();
        let ObjectKind::Sky(sky) = &kind else { panic!("{kind:?}") };
        assert_eq!((sky.time, sky.disc_height), (None, 50.0));
        assert!(!ron::to_string(&kind).unwrap().contains("time"), "not written without one");

        let evening = ObjectKind::Sky(Sky { time: Some(18.5), ..sky.clone() });
        let text = ron::to_string(&evening).unwrap();
        assert_eq!(ron::from_str::<ObjectKind>(&text).unwrap(), evening, "{text}");
    }

    /// An older level's Solid off (`no_collision: true`) is the No Collision
    /// filter: it collides with nothing, and is saved so.
    #[test]
    fn an_older_levels_solid_off_is_no_collision() {
        let mut app = crate::testing::test_app(60.0);
        let shape = Shape::Cuboid { size: [1.0; 3] };
        let old = LevelObjectData { no_collision: true, ..crate::testing::solid(shape.clone(), Transform::IDENTITY) };
        let ghost = spawn_object(app.world_mut(), &old);
        let solid = spawn_object(app.world_mut(), &crate::testing::solid(shape, Transform::from_xyz(3.0, 0.0, 0.0)));
        app.update();
        assert!(app.world().get::<NoCollision>(ghost).is_some() && app.world().get::<NoCollision>(solid).is_none());
        let data = object_data(app.world().entity(ghost)).unwrap();
        assert_eq!((data.collision.filter.as_str(), data.no_collision), ("No Collision", false));
        let text = ron::to_string(&data).unwrap();
        assert!(text.contains("filter:\"No Collision\"") && !text.contains("no_collision"), "{text}");
        let again: LevelObjectData = ron::from_str(&text).unwrap();
        assert_eq!(again, data);
        assert!(object_data(app.world().entity(solid)).unwrap().collision.is_default(), "nothing written for the others");
    }
}
