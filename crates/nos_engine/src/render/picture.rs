//! The picture's light, once a view is drawn (lit per pixel only): **bloom**,
//! the glow around what's brighter than the screen can show, and **tone
//! mapping**, which fits the light of the view into what a screen can show
//! (Unreal: the Bloom, Exposure and Film settings of a post-process volume).
//!
//! Lit per vertex none of it runs: light there is at most the PS2's twice a
//! surface's colour and the picture is drawn as it's shown, as always. Lit per
//! pixel, a lamp close to a wall gives many times what a screen shows. Cameras
//! then draw into a picture that keeps such light (`Camera::hdr`, 16-bit
//! floats), and in this order:
//!
//! 1. surfaces, sky, particles, each as bright as it is (no colour levels yet)
//! 2. bloom (Bevy's own)
//! 3. tone mapping, then the level's colour levels and dither (`picture.wgsl`,
//!    one pass)
//! 4. screen effects (the Effect Volumes' and the camera's), on colours of 0
//!    to 1 as before
//!
//! Screen widgets are drawn on the finished picture by another camera, so they
//! keep their colours. A security camera's picture goes through the same
//! before a TV shows it, but for the Exposure of Effect Volumes set to
//! Everywhere: the TV is a thing in the level, so that counts when the TV is
//! looked at, and would count twice ([`final_picture`]).
//!
//! The tone curve is ours, not one of Bevy's: those change every colour, also
//! the dark ones. This one leaves colours as they are
//! up to where its shoulder starts and only presses down what's brighter,
//! keeping its hue and whitening it slowly (as the Khronos group's PBR Neutral
//! tone mapper does), with a toe to darken the darks if wanted.
//!
//! What it's set to ([`Picture`], worked out each frame for each camera) is the
//! engine's defaults, then each Effect Volume's the view is in by priority
//! ([`PostProcessVolume::picture`]; one set to Everywhere is in it wherever it
//! is), each value moved towards the volume's by how far inside it is, then the
//! camera's own from game code ([`CameraPicture`]), as Unreal blends
//! `FPostProcessSettings`. A setting not set ([`PictureSettings`]) leaves what's
//! under it. Level Settings has none of it, as Unreal 5's World Settings has no
//! post-process settings: a level without an Effect Volume is drawn with the
//! engine's own.
//!
//! Players can switch each off ([`crate::settings::ScreenSettings`]:
//! `tone_mapping`, `bloom_quality`). With both off the picture is drawn as it
//! was before there were any.

use bevy::{
    asset::{load_internal_asset, weak_handle},
    core_pipeline::{
        bloom::{Bloom, BloomCompositeMode, BloomPrefilter},
        core_3d::graph::{Core3d, Node3d},
        fullscreen_vertex_shader::fullscreen_shader_vertex_state,
    },
    ecs::query::QueryItem,
    pbr::ScreenSpaceAmbientOcclusion,
    prelude::*,
    render::{
        render_graph::{NodeRunError, RenderGraphApp, RenderGraphContext, RenderLabel, ViewNode, ViewNodeRunner},
        render_resource::{
            binding_types::{texture_2d, uniform_buffer_sized},
            *,
        },
        renderer::{RenderContext, RenderDevice},
        sync_world::RenderEntity,
        view::ViewTarget,
        Extract, ExtractSchedule, Render, RenderApp, RenderSet,
    },
    transform::TransformSystem,
};
use serde::{Deserialize, Serialize};

use super::{
    ambient_occlusion::{AmbientOcclusion, DrawnWith},
    draw_mode::{DrawMode, ShowFlags},
    fog_wall,
    lighting::{per_pixel, ActiveLightingMethod},
    post_process_volume::{volumes_in_order, IgnorePostProcessVolumes, PostProcessVolume},
    screen_effect::{can_have_effects, ScreenEffectLabel},
    time_of_day::EnvironmentNow,
    volumetric_fog::VolumetricFog,
};
use crate::{
    actor::StopSet,
    cctv::Lens,
    level::{ListOrder, LevelObject},
    settings::UserSettings,
    EngineMode,
};

const PICTURE_SHADER: Handle<Shader> = weak_handle!("2e7b9c14-5d3f-4a68-b1c0-9f8e7d6c5b4a");

/// The shader switch for what's drawn into a picture that keeps light brighter
/// than a screen shows: colour levels and dither then wait for tone mapping.
pub(super) const HIGH_RANGE: &str = "HIGH_RANGE";

// ---------------------------------------------------------------------------
// Settings
// ---------------------------------------------------------------------------

/// How good (and how costly) an effect is drawn: a player's choice, off too.
/// Unreal: a scalability group's quality (`sg.PostProcessQuality`,
/// `r.BloomQuality`); Unity: a quality level.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, Reflect)]
pub enum EffectQuality {
    /// Not drawn, at no cost.
    Off,
    Low,
    #[default]
    Medium,
    High,
}

impl EffectQuality {
    pub const ALL: [EffectQuality; 4] = [EffectQuality::Off, EffectQuality::Low, EffectQuality::Medium, EffectQuality::High];

    /// The name shown in the editor.
    pub fn name(self) -> &'static str {
        match self {
            EffectQuality::Off => "Off",
            EffectQuality::Low => "Low",
            EffectQuality::Medium => "Medium",
            EffectQuality::High => "High",
        }
    }

    /// Whether the effect is drawn at all.
    pub fn is_on(self) -> bool {
        self != EffectQuality::Off
    }

    /// Its number in the C API: 0 (off) to 3.
    pub fn index(self) -> u32 {
        self as u32
    }

    pub fn from_index(index: u32) -> Option<Self> {
        Self::ALL.get(index as usize).copied()
    }

    /// Pixels from top to bottom of the picture bloom is blurred in: 256, 512
    /// (Bevy's default) or 1024.
    pub fn bloom_lines(self) -> u32 {
        match self {
            EffectQuality::Off | EffectQuality::Low => 256,
            EffectQuality::Medium => 512,
            EffectQuality::High => 1024,
        }
    }
}

/// One of the [`PictureSettings`], for `screen.set_picture_value`. The number
/// is C++'s.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PictureSetting {
    Exposure = 0,
    Toe = 1,
    Shoulder = 2,
    Bloom = 3,
    BloomThreshold = 4,
    AmbientOcclusion = 5,
    OcclusionRadius = 6,
    VolumetricFog = 7,
    FogBrightness = 8,
    FogScattering = 9,
    FogDistance = 10,
    FogBakedLight = 11,
}

impl PictureSetting {
    pub const ALL: [PictureSetting; 12] = [
        PictureSetting::Exposure,
        PictureSetting::Toe,
        PictureSetting::Shoulder,
        PictureSetting::Bloom,
        PictureSetting::BloomThreshold,
        PictureSetting::AmbientOcclusion,
        PictureSetting::OcclusionRadius,
        PictureSetting::VolumetricFog,
        PictureSetting::FogBrightness,
        PictureSetting::FogScattering,
        PictureSetting::FogDistance,
        PictureSetting::FogBakedLight,
    ];

    pub fn from_index(index: u32) -> Option<Self> {
        Self::ALL.get(index as usize).copied()
    }

    /// The smallest and largest it can be.
    pub fn range(self) -> (f32, f32) {
        match self {
            PictureSetting::Exposure => (-8.0, 8.0),
            PictureSetting::Toe | PictureSetting::Shoulder => (0.0, 1.0),
            PictureSetting::Bloom | PictureSetting::AmbientOcclusion => (0.0, 4.0),
            PictureSetting::BloomThreshold => (0.0, 8.0),
            PictureSetting::OcclusionRadius => (0.05, 5.0),
            PictureSetting::VolumetricFog | PictureSetting::FogBrightness => (0.0, 1.0),
            PictureSetting::FogScattering => (-0.9, 0.9),
            PictureSetting::FogDistance => (1.0, 500.0),
            PictureSetting::FogBakedLight => (0.0, 8.0),
        }
    }

    /// `value` kept in its range; none for one that isn't a number.
    fn clamped(self, value: f32) -> Option<f32> {
        let (least, most) = self.range();
        (!value.is_nan()).then(|| value.clamp(least, most))
    }
}

/// What an Effect Volume or a camera sets of the picture; one not set leaves
/// what's under it ([`Picture`]'s defaults under them all). Counts only lit per
/// pixel, but for the colour levels and dither, which count in both lighting
/// methods and only in an Effect Volume set to Everywhere (a camera's own never
/// has them). Unreal: `FPostProcessSettings`, each with its `bOverride_`
/// switch.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PictureSettings {
    /// How much brighter (or darker, below 0) the view is before tone mapping,
    /// in stops: 1 is twice the light. An Effect Volume's set to Everywhere
    /// isn't in a placed Camera's picture, as the TV showing it gets it.
    /// Unreal: `AutoExposureBias`,
    /// "Exposure Compensation".
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exposure: Option<f32>,
    /// 0 to 1: how much darker the darks get. Unreal: `FilmToe`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub toe: Option<f32>,
    /// 0 to 1: how much of the bright end is pressed together to fit in what's
    /// brighter than the screen can show. 0 cuts it off there; colours darker
    /// than 1 - shoulder stay as they are. Unreal: `FilmShoulder`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shoulder: Option<f32>,
    /// How strong the glow around bright things is; 0 for none. Unreal:
    /// `BloomIntensity`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bloom: Option<f32>,
    /// How bright something has to be to glow: 1 is the brightest a screen
    /// shows. Unreal: `BloomThreshold`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bloom_threshold: Option<f32>,
    /// How much darker corners and places where things touch get, of the light
    /// from all around ([`super::ambient_occlusion`]): 1 is as much as is
    /// hidden from it, 0 none. Unreal: `AmbientOcclusionIntensity`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ambient_occlusion: Option<f32>,
    /// How near things have to be to darken each other so, metres. Unreal:
    /// `AmbientOcclusionRadius`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub occlusion_radius: Option<f32>,
    /// How thick the air is that light shows up in ([`super::volumetric_fog`]):
    /// about the share of light lost in a metre, so at 0.05 half is left after
    /// 14 m; 0 for none. Unreal: an Exponential Height Fog's Volumetric Fog with
    /// its `FogDensity`, `VolumetricFogExtinctionScale`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub volumetric_fog: Option<f32>,
    /// How much of the light it meets that fog passes on, 0 (black smoke) to 1
    /// (white mist). Unreal: `VolumetricFogAlbedo`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fog_brightness: Option<f32>,
    /// Which way light goes on in that fog, -0.9 to 0.9: above 0 on the way it
    /// was going, so shafts are brightest looking towards their light; 0 all
    /// ways alike. Unreal: `VolumetricFogScatteringDistribution`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fog_scattering: Option<f32>,
    /// How far from the eye that fog is worked out, metres; less is finer.
    /// Unreal: `VolumetricFogDistance`, its View Distance.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fog_distance: Option<f32>,
    /// How much of the baked light that fog shows, lit per pixel: the light
    /// probes' (Baked lights', a baked sun's and what bounces), which it takes in
    /// place of their real-time light; 1 as it is, 0 none, more brighter.
    /// Unreal: an Exponential Height Fog's Static Lighting Scattering Intensity.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fog_baked_light: Option<f32>,
    /// Levels per colour channel the whole level is drawn in, 0 to 255: 31 is
    /// the PS2's 16-bit colour, 0 full colour. Unlike the others it counts in
    /// both lighting methods, and only in an Effect Volume set to Everywhere, as
    /// lit per vertex every surface is drawn in it for all views at once
    /// ([`super::post_process_volume::level_colour_levels`]). Unreal has none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color_levels: Option<f32>,
    /// A 4x4 ordered pattern that hides the steps between colour levels; as
    /// `color_levels`, only in an Effect Volume set to Everywhere. Unreal has
    /// none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dither: Option<bool>,
}

impl PictureSettings {
    /// Nothing set (then not saved).
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    pub fn get(&self, setting: PictureSetting) -> Option<f32> {
        match setting {
            PictureSetting::Exposure => self.exposure,
            PictureSetting::Toe => self.toe,
            PictureSetting::Shoulder => self.shoulder,
            PictureSetting::Bloom => self.bloom,
            PictureSetting::BloomThreshold => self.bloom_threshold,
            PictureSetting::AmbientOcclusion => self.ambient_occlusion,
            PictureSetting::OcclusionRadius => self.occlusion_radius,
            PictureSetting::VolumetricFog => self.volumetric_fog,
            PictureSetting::FogBrightness => self.fog_brightness,
            PictureSetting::FogScattering => self.fog_scattering,
            PictureSetting::FogDistance => self.fog_distance,
            PictureSetting::FogBakedLight => self.fog_baked_light,
        }
    }

    pub fn set(&mut self, setting: PictureSetting, value: Option<f32>) {
        *match setting {
            PictureSetting::Exposure => &mut self.exposure,
            PictureSetting::Toe => &mut self.toe,
            PictureSetting::Shoulder => &mut self.shoulder,
            PictureSetting::Bloom => &mut self.bloom,
            PictureSetting::BloomThreshold => &mut self.bloom_threshold,
            PictureSetting::AmbientOcclusion => &mut self.ambient_occlusion,
            PictureSetting::OcclusionRadius => &mut self.occlusion_radius,
            PictureSetting::VolumetricFog => &mut self.volumetric_fog,
            PictureSetting::FogBrightness => &mut self.fog_brightness,
            PictureSetting::FogScattering => &mut self.fog_scattering,
            PictureSetting::FogDistance => &mut self.fog_distance,
            PictureSetting::FogBakedLight => &mut self.fog_baked_light,
        } = value;
    }
}

/// What a view's picture is drawn with: every setting, as the engine, the
/// volumes it's in and the camera leave it. Unreal: `FFinalPostProcessSettings`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Picture {
    pub exposure: f32,
    pub toe: f32,
    pub shoulder: f32,
    pub bloom: f32,
    pub bloom_threshold: f32,
    pub ambient_occlusion: f32,
    pub occlusion_radius: f32,
    pub volumetric_fog: f32,
    pub fog_brightness: f32,
    pub fog_scattering: f32,
    pub fog_distance: f32,
    pub fog_baked_light: f32,
}

impl Default for Picture {
    /// The engine's own look: dark and middling colours exactly as lit, the
    /// brightest pressed together a little, a faint glow around only the
    /// brightest things, corners as dark as they'd be, clear air.
    fn default() -> Self {
        Self {
            exposure: 0.0,
            toe: 0.0,
            // The user's choice over 0.4: brighter highlights, at the price of
            // detail in walls right beside a lamp, nearly one colour.
            shoulder: 0.2,
            bloom: 1.0,
            bloom_threshold: 0.8,
            ambient_occlusion: 1.0,
            occlusion_radius: 1.0,
            volumetric_fog: 0.0,
            fog_brightness: 1.0,
            fog_scattering: 0.2,
            fog_distance: 60.0,
            fog_baked_light: 1.0,
        }
    }
}

impl Picture {
    pub fn get(&self, setting: PictureSetting) -> f32 {
        match setting {
            PictureSetting::Exposure => self.exposure,
            PictureSetting::Toe => self.toe,
            PictureSetting::Shoulder => self.shoulder,
            PictureSetting::Bloom => self.bloom,
            PictureSetting::BloomThreshold => self.bloom_threshold,
            PictureSetting::AmbientOcclusion => self.ambient_occlusion,
            PictureSetting::OcclusionRadius => self.occlusion_radius,
            PictureSetting::VolumetricFog => self.volumetric_fog,
            PictureSetting::FogBrightness => self.fog_brightness,
            PictureSetting::FogScattering => self.fog_scattering,
            PictureSetting::FogDistance => self.fog_distance,
            PictureSetting::FogBakedLight => self.fog_baked_light,
        }
    }

    /// Moved `amount` (0 to 1) of the way to what `settings` sets; the rest
    /// stays. Unreal: `FSceneView::OverridePostProcessSettings`.
    fn moved_to(mut self, settings: &PictureSettings, amount: f32) -> Self {
        for setting in PictureSetting::ALL {
            let Some(to) = settings.get(setting).and_then(|v| setting.clamped(v)) else { continue };
            let now = match setting {
                PictureSetting::Exposure => &mut self.exposure,
                PictureSetting::Toe => &mut self.toe,
                PictureSetting::Shoulder => &mut self.shoulder,
                PictureSetting::Bloom => &mut self.bloom,
                PictureSetting::BloomThreshold => &mut self.bloom_threshold,
                PictureSetting::AmbientOcclusion => &mut self.ambient_occlusion,
                PictureSetting::OcclusionRadius => &mut self.occlusion_radius,
                PictureSetting::VolumetricFog => &mut self.volumetric_fog,
                PictureSetting::FogBrightness => &mut self.fog_brightness,
                PictureSetting::FogScattering => &mut self.fog_scattering,
                PictureSetting::FogDistance => &mut self.fog_distance,
                PictureSetting::FogBakedLight => &mut self.fog_baked_light,
            };
            // Exactly `to` all the way there, so a value set reads back as set.
            *now = *now * (1.0 - amount) + to * amount;
        }
        self
    }
}

/// What a view's picture is drawn with: the engine's own, then the settings of
/// `volumes` (each with how much the view is in it, 0 to 1), lowest priority
/// first, then the camera's `own`. `on_a_screen` for a placed Camera's, whose
/// picture is only seen on a TV in the level: without the Exposure of volumes
/// set to Everywhere, which the TV gets when it's looked at. Volumes with a box
/// the camera is in count fully, as they're about that camera's own picture.
pub fn final_picture<'a>(
    volumes: impl IntoIterator<Item = (&'a PostProcessVolume, f32)>,
    own: &PictureSettings,
    on_a_screen: bool,
) -> Picture {
    let mut volumes: Vec<(&PostProcessVolume, f32)> = volumes.into_iter().filter(|(_, amount)| *amount > 0.0).collect();
    // Stable: volumes of the same priority keep the order they're given in.
    volumes.sort_by(|a, b| a.0.priority.total_cmp(&b.0.priority));
    let mut picture = Picture::default();
    for (volume, amount) in volumes {
        let everywhere = volume.unbound && on_a_screen;
        let settings = PictureSettings { exposure: volume.picture.exposure.filter(|_| !everywhere), ..volume.picture };
        picture = picture.moved_to(&settings, amount);
    }
    picture.moved_to(own, 1.0)
}

/// A colour (linear light) after exposure and tone mapping, as `picture.wgsl`
/// works it out; the two must match.
pub fn tone_map(colour: Vec3, picture: &Picture) -> Vec3 {
    let colour = colour.max(Vec3::ZERO) * picture.exposure.exp2();
    let peak = colour.max_element();
    if peak <= 0.0 {
        return Vec3::ZERO;
    }
    // The brightest of red, green and blue is moved and the others with it, so
    // the colour keeps its hue.
    let after_toe = peak * peak / (peak + TOE_REACH * picture.toe);
    let mut to = after_toe;
    let start = 1.0 - picture.shoulder;
    if to > start {
        let over = to - start;
        to = start + picture.shoulder * over / (over + picture.shoulder);
    }
    // The further it was pressed down, the whiter: very bright light is white.
    let whiter = 1.0 - 1.0 / (WHITENING * (after_toe - to) + 1.0);
    // Mixed in square roots, close to how bright things look: mixed as light, a
    // little white turns pink to salmon and cyan to mint.
    let mixed = (colour * (to / peak)).powf(0.5).lerp(Vec3::splat(to.sqrt()), whiter);
    mixed * mixed
}

/// How bright (linear) the toe reaches at 1: there a colour gets half its light.
const TOE_REACH: f32 = 0.1;
/// How fast light brighter than the screen turns white (PBR Neutral's 0.15).
const WHITENING: f32 = 0.15;

// ---------------------------------------------------------------------------
// On a camera
// ---------------------------------------------------------------------------

/// On a camera: what game code set of its picture (`screen.set_picture_value`),
/// over the Effect Volumes'; gone when play stops. Unreal: a
/// camera's `PostProcessSettings`.
#[derive(Component, Clone, Copy, Debug, Default, PartialEq)]
pub struct CameraPicture(pub PictureSettings);

/// On a camera lit per pixel: what its picture is drawn with this frame. Not
/// there when there's nothing to do after drawing (lit per vertex, both
/// switched off in a view without volumetric fog, a view mode that shows numbers
/// as colours).
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct FinalPicture {
    pub picture: Picture,
    /// Off: light brighter than the screen is cut off, exposure left out.
    pub tone_mapping: bool,
    pub color_levels: f32,
    pub dither: bool,
}

/// Bevy's bloom as our settings say, for a picture `lines` pixels high; none
/// when there's nothing to see of it.
fn bloom(picture: &Picture, tone_mapping: bool, quality: EffectQuality, lines: u32) -> Option<Bloom> {
    if !quality.is_on() || picture.bloom <= 0.0 {
        return None;
    }
    // Bloom comes before exposure, and its threshold is what's seen.
    let exposure = if tone_mapping { picture.exposure } else { 0.0 };
    Some(Bloom {
        intensity: picture.bloom * BLOOM_SHARE,
        prefilter: BloomPrefilter { threshold: picture.bloom_threshold / exposure.exp2(), threshold_softness: 0.5 },
        composite_mode: BloomCompositeMode::Additive,
        // Not blurred in a bigger picture than it is (a security camera's).
        max_mip_dimension: quality.bloom_lines().min(lines).max(16),
        ..Bloom::NATURAL
    })
}

/// Bevy's bloom intensity at our 1.
const BLOOM_SHARE: f32 = 0.1;

fn same_bloom(a: &Bloom, b: &Bloom) -> bool {
    a.intensity == b.intensity && a.prefilter.threshold == b.prefilter.threshold && a.max_mip_dimension == b.max_mip_dimension
}

/// Each 3D camera's [`FinalPicture`], bloom, ambient occlusion and volumetric
/// fog, from where it is now, and whether it draws into a picture that keeps
/// bright light.
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
fn update_pictures(
    mut commands: Commands,
    method: Option<Res<ActiveLightingMethod>>,
    (draw, show): (Option<Res<DrawMode>>, Option<Res<ShowFlags>>),
    env: EnvironmentNow,
    settings: Option<Res<UserSettings>>,
    mut cameras: Query<
        (
            (Entity, &mut Camera, &GlobalTransform, Option<&Projection>, Option<&ChildOf>, Has<Lens>),
            (Option<&FinalPicture>, Option<&Bloom>, Option<&AmbientOcclusion>, Option<&VolumetricFog>),
        ),
        (With<Camera3d>, Without<IgnorePostProcessVolumes>),
    >,
    own: Query<&CameraPicture>,
    objects: Query<(&LevelObject, &GlobalTransform, Option<&ListOrder>)>,
) {
    let chosen = settings.map_or_else(default, |s| s.applied().clone());
    let (tone_mapping, quality, occlusion) = (chosen.tone_mapping, chosen.bloom_quality, chosen.ambient_occlusion_quality);
    let lit = per_pixel(method) && draw.as_ref().is_none_or(|d| d.shows_bright_light());
    // Each goes without the others.
    let on = lit && (tone_mapping || quality.is_on());
    let occludes = lit && occlusion.is_on();
    let air_shown = draw.as_ref().is_none_or(|d| d.shows_fog()) && show.as_ref().is_none_or(|s| s.fog);
    let fogs = lit && air_shown && chosen.volumetric_fog_quality.is_on();
    // Where the distance fog hides everything.
    let fog_end = fog_wall(&env, draw.as_deref(), show.as_deref());
    let any = on || occludes || fogs;
    let volumes = if any { volumes_in_order(&objects) } else { Vec::new() };
    for ((entity, mut camera, place, projection, parent, on_a_screen), (has_picture, has_bloom, has_occlusion, has_fog)) in &mut cameras {
        if any && !camera.is_active {
            continue;
        }
        let picture = any.then(|| {
            let at = place.translation();
            let inside = volumes.iter().map(|(volume, place)| (*volume, volume.weight_at(place, at)));
            // A Camera object's is on the object, its lens draws.
            let own = own.get(entity).or_else(|_| parent.map_or(Err(()), |p| own.get(p.parent()).map_err(drop)));
            let own = own.map_or_else(|_| default(), |own| own.0);
            final_picture(inside, &own, on_a_screen)
        });
        // Only what was set here is taken off.
        match (picture.filter(|_| occludes).and_then(|p| AmbientOcclusion::of(&p, occlusion)), has_occlusion) {
            (Some(wanted), None) => {
                // With Bevy's own switch, which brings the prepasses.
                commands.entity(entity).insert((wanted, ScreenSpaceAmbientOcclusion::default()));
            }
            (Some(wanted), Some(has)) if *has != wanted => {
                commands.entity(entity).insert(wanted);
            }
            (None, Some(_)) => {
                commands.entity(entity).remove::<DrawnWith>();
            }
            _ => {}
        }
        // The flat views (Top, Front) have none, as the eye is nowhere in them.
        let flat = matches!(projection, Some(Projection::Orthographic(_)));
        let fog = picture.filter(|_| fogs && !flat).and_then(|p| VolumetricFog::of(&p, chosen.volumetric_fog_quality, fog_end, env.sun_fog_glow));
        match (fog, has_fog) {
            (Some(wanted), has) if has != Some(&wanted) => {
                commands.entity(entity).insert(wanted);
            }
            (None, Some(_)) => {
                commands.entity(entity).remove::<VolumetricFog>();
            }
            _ => {}
        }
        // Fog goes over the sky once that's drawn, so colour levels have to wait
        // until after it, with the others off too.
        let Some(picture) = picture.filter(|_| on || fog.is_some()) else {
            if has_picture.is_some() {
                camera.hdr = false;
                commands.entity(entity).remove::<(FinalPicture, Bloom)>();
            }
            continue;
        };
        // Looked at first: a camera written to counts as changed.
        if !camera.hdr {
            camera.hdr = true;
        }
        let wanted = FinalPicture { picture, tone_mapping, color_levels: env.color_levels, dither: env.dither };
        if has_picture != Some(&wanted) {
            commands.entity(entity).insert(wanted);
        }
        let lines = camera.physical_target_size().map_or(quality.bloom_lines(), |size| size.y);
        match (bloom(&picture, tone_mapping, quality, lines), has_bloom) {
            (Some(wanted), has) if has.is_none_or(|has| !same_bloom(has, &wanted)) => {
                commands.entity(entity).insert(wanted);
            }
            (None, Some(_)) => {
                commands.entity(entity).remove::<Bloom>();
            }
            _ => {}
        }
    }
}

// --- Game code ---

/// See `ScreenGroup::set_picture_value` (`None` for `reset_picture_value`).
pub(crate) fn set_picture_value(world: &mut World, camera: Entity, setting: PictureSetting, value: Option<f32>) -> bool {
    if world.get_entity(camera).is_err() || !can_have_effects(world, camera) {
        return false;
    }
    let value = match value.map(|v| setting.clamped(v)) {
        Some(None) => return false,
        Some(value) => value,
        None => None,
    };
    let mut own = world.get::<CameraPicture>(camera).copied().unwrap_or_default();
    own.0.set(setting, value);
    if own.0.is_empty() {
        world.entity_mut(camera).remove::<CameraPicture>();
    } else {
        world.entity_mut(camera).insert(own);
    }
    true
}

/// See `ScreenGroup::picture_value`.
pub(crate) fn picture_value(world: &mut World, camera: Entity, setting: PictureSetting) -> f32 {
    if world.get_entity(camera).is_err() || !can_have_effects(world, camera) {
        return 0.0;
    }
    let on_a_screen = world.get::<Camera3d>(camera).is_none() || world.get::<Lens>(camera).is_some();
    let own = world.get::<CameraPicture>(camera).copied().unwrap_or_default().0;
    let at = world.get::<GlobalTransform>(camera).map_or(Vec3::ZERO, |place| place.translation());
    let mut state = bevy::ecs::system::SystemState::<Query<(&LevelObject, &GlobalTransform, Option<&ListOrder>)>>::new(world);
    let objects = state.get(world);
    let volumes = volumes_in_order(&objects);
    let inside = volumes.iter().map(|(volume, place)| (*volume, volume.weight_at(place, at)));
    final_picture(inside, &own, on_a_screen).get(setting)
}

/// What game code set of the cameras' pictures goes when play stops.
fn forget_camera_pictures(mut commands: Commands, cameras: Query<Entity, With<CameraPicture>>) {
    for camera in &cameras {
        commands.entity(camera).remove::<CameraPicture>();
    }
}

/// Added after [`ScreenEffectPlugin`](super::screen_effect::ScreenEffectPlugin),
/// whose place in drawing it goes before.
pub struct PicturePlugin;

impl Plugin for PicturePlugin {
    fn build(&self, app: &mut App) {
        load_internal_asset!(app, PICTURE_SHADER, "picture.wgsl", Shader::from_wgsl);
        app.register_type::<EffectQuality>()
            .add_systems(PostUpdate, update_pictures.after(TransformSystem::TransformPropagate))
            .add_systems(OnExit(EngineMode::Playing), forget_camera_pictures.in_set(StopSet::Cleanup));
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else { return };
        render_app
            .add_systems(ExtractSchedule, extract_pictures)
            .add_systems(Render, prepare_pictures.in_set(RenderSet::PrepareResources))
            .add_render_graph_node::<ViewNodeRunner<PictureNode>>(Core3d, PictureLabel)
            // After bloom (before Bevy's tone mapping, which is off), before
            // the screen effects.
            .add_render_graph_edges(Core3d, (Node3d::Tonemapping, PictureLabel, ScreenEffectLabel));
    }

    fn finish(&self, app: &mut App) {
        if let Some(render_app) = app.get_sub_app_mut(RenderApp) {
            render_app.init_resource::<PicturePipeline>();
        }
    }
}

// ---------------------------------------------------------------------------
// Drawing
// ---------------------------------------------------------------------------

/// `Picture` in `picture.wgsl`, as its numbers.
fn shader_numbers(shown: &FinalPicture) -> [f32; 8] {
    let switch = |on: bool| if on { 1.0 } else { 0.0 };
    let Picture { exposure, toe, shoulder, .. } = shown.picture;
    [exposure.exp2(), toe, shoulder, switch(shown.tone_mapping), shown.color_levels, switch(shown.dither), 0.0, 0.0]
}

#[derive(Component)]
struct ExtractedPicture([f32; 8]);

#[derive(Component)]
struct PreparedPicture(Buffer);

fn extract_pictures(mut commands: Commands, cameras: Extract<Query<(RenderEntity, Option<&FinalPicture>), With<Camera3d>>>) {
    for (view, shown) in &cameras {
        let Ok(mut view) = commands.get_entity(view) else { continue };
        match shown {
            Some(shown) => drop(view.insert(ExtractedPicture(shader_numbers(shown)))),
            None => drop(view.remove::<(ExtractedPicture, PreparedPicture)>()),
        }
    }
}

fn prepare_pictures(
    mut commands: Commands,
    views: Query<(Entity, &ExtractedPicture)>,
    pipeline: Res<PicturePipeline>,
    mut cache: ResMut<PipelineCache>,
    device: Res<RenderDevice>,
) {
    for (view, picture) in &views {
        // Waited for, as Bevy's last pass is: without it the picture would be
        // seen with its bright light cut off for a moment.
        cache.block_on_render_pipeline(pipeline.pipeline);
        let buffer = device.create_buffer_with_data(&BufferInitDescriptor {
            label: Some("picture_settings"),
            contents: &picture.0.iter().flat_map(|n| n.to_le_bytes()).collect::<Vec<u8>>(),
            usage: BufferUsages::UNIFORM,
        });
        commands.entity(view).insert(PreparedPicture(buffer));
    }
}

#[derive(Debug, Hash, PartialEq, Eq, Clone, RenderLabel)]
struct PictureLabel;

#[derive(Default)]
struct PictureNode;

impl ViewNode for PictureNode {
    type ViewQuery = (&'static ViewTarget, &'static PreparedPicture);

    fn run(
        &self,
        _graph: &mut RenderGraphContext,
        render_context: &mut RenderContext,
        (target, prepared): QueryItem<Self::ViewQuery>,
        world: &World,
    ) -> Result<(), NodeRunError> {
        let pipeline = world.resource::<PicturePipeline>();
        let Some(draw) = world.resource::<PipelineCache>().get_render_pipeline(pipeline.pipeline) else { return Ok(()) };
        if !target.is_hdr() {
            return Ok(());
        }
        let post = target.post_process_write();
        let bind_group = render_context.render_device().create_bind_group(
            "picture_bind_group",
            &pipeline.layout,
            &BindGroupEntries::sequential((post.source, prepared.0.as_entire_binding())),
        );
        let mut pass = render_context.begin_tracked_render_pass(RenderPassDescriptor {
            label: Some("picture_pass"),
            color_attachments: &[Some(RenderPassColorAttachment {
                view: post.destination,
                resolve_target: None,
                ops: Operations::default(),
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
        });
        pass.set_bind_group(0, &bind_group, &[]);
        pass.set_render_pipeline(draw);
        pass.draw(0..3, 0..1);
        Ok(())
    }
}

#[derive(Resource)]
struct PicturePipeline {
    layout: BindGroupLayout,
    pipeline: CachedRenderPipelineId,
}

impl FromWorld for PicturePipeline {
    fn from_world(world: &mut World) -> Self {
        let layout = world.resource::<RenderDevice>().create_bind_group_layout(
            "picture_bind_group_layout",
            &BindGroupLayoutEntries::sequential(
                ShaderStages::FRAGMENT,
                (texture_2d(TextureSampleType::Float { filterable: false }), uniform_buffer_sized(false, None)),
            ),
        );
        let pipeline = world.resource::<PipelineCache>().queue_render_pipeline(RenderPipelineDescriptor {
            label: Some("picture_pipeline".into()),
            layout: vec![layout.clone()],
            vertex: fullscreen_shader_vertex_state(),
            fragment: Some(FragmentState {
                shader: PICTURE_SHADER,
                shader_defs: vec![],
                entry_point: "fragment".into(),
                targets: vec![Some(ColorTargetState {
                    format: ViewTarget::TEXTURE_FORMAT_HDR,
                    blend: None,
                    write_mask: ColorWrites::ALL,
                })],
            }),
            primitive: PrimitiveState::default(),
            depth_stencil: None,
            multisample: MultisampleState::default(),
            push_constant_ranges: vec![],
            zero_initialize_workgroup_memory: false,
        });
        Self { layout, pipeline }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::core_pipeline::prepass::{DepthPrepass, NormalPrepass};
    use crate::{
        level::{spawn_object, LevelObjectData, ObjectKind},
        project::ProjectSettings,
        render::{lighting::LightingMethod, NosEnvironment},
        testing::{test_app, test_app_with},
    };

    #[test]
    fn dark_and_middling_colours_stay_as_lit_and_bright_ones_fit_in() {
        let look = Picture::default();
        let dark = Vec3::new(0.02, 0.01, 0.005);
        assert!((tone_map(dark, &look) - dark).length() < 1e-6, "the darks as they are");
        let middling = Vec3::new(0.55, 0.3, 0.2);
        assert!((tone_map(middling, &look) - middling).length() < 1e-6);
        let bright = Vec3::new(0.79, 0.3, 0.2);
        assert!((tone_map(bright, &look) - bright).length() < 1e-6, "only the brightest fifth is pressed together");

        // Brighter: in order, never past the screen's brightest, hue kept.
        let warm = Vec3::new(1.0, 0.6, 0.3);
        let shown: Vec<Vec3> = [0.8, 1.0, 2.0, 8.0, 64.0].map(|light| tone_map(warm * light, &look)).to_vec();
        for (less, more) in shown.iter().zip(&shown[1..]) {
            assert!(less.x < more.x && more.x <= 1.0, "{shown:?}");
            assert!(more.x >= more.y && more.y >= more.z, "still warm: {more}");
        }
        assert!(shown[4].z > 0.8, "the very brightest is nearly white: {}", shown[4]);

        // Getting whiter, a neon's colour doesn't turn into another: pink not to
        // salmon (some 3 to 6 degrees round before), cyan not to mint.
        for neon in [Vec3::new(1.0, 0.04, 0.2), Vec3::new(0.06, 1.0, 0.75), Vec3::new(0.5, 0.05, 1.0)] {
            let hue = |c: Vec3| Hsva::from(Color::linear_rgb(c.x, c.y, c.z)).hue;
            for light in [1.5, 2.0, 4.0, 8.0] {
                let (before, after) = (hue(neon), hue(tone_map(neon * light, &look)));
                assert!((before - after).abs() < 2.0, "{neon} at {light}: {before} to {after}");
            }
        }

        // No shoulder: cut off at the screen's brightest, nothing below it changed.
        let cut = Picture { shoulder: 0.0, ..look };
        assert!((tone_map(Vec3::splat(0.99), &cut) - Vec3::splat(0.99)).length() < 1e-6);
        assert_eq!(tone_map(Vec3::splat(3.0), &cut), Vec3::ONE);
        assert_eq!(tone_map(Vec3::splat(1.0), &cut), Vec3::ONE);

        // The toe darkens the darks far more than the rest; exposure is in stops.
        let toe = Picture { toe: 1.0, ..look };
        assert!(tone_map(dark, &toe).x < dark.x * 0.2);
        assert!(tone_map(middling, &toe).x > middling.x * 0.8);
        let brighter = Picture { exposure: 1.0, ..look };
        assert!((tone_map(dark, &brighter) - dark * 2.0).length() < 1e-6);
        assert_eq!(tone_map(Vec3::ZERO, &toe), Vec3::ZERO);
        assert_eq!(tone_map(Vec3::splat(-1.0), &look), Vec3::ZERO, "no light below none");
    }

    /// The shader's numbers are this file's.
    #[test]
    fn the_shader_tone_maps_the_same() {
        let shader = include_str!("picture.wgsl");
        assert!(shader.contains(&format!("const TOE_REACH: f32 = {TOE_REACH};")));
        assert!(shader.contains(&format!("const WHITENING: f32 = {WHITENING};")));
        let fields: Vec<&str> = shader.split("struct Picture {").nth(1).unwrap().split('}').next().unwrap()
            .lines().filter_map(|l| l.trim().strip_suffix(": f32,")).collect();
        assert_eq!(fields, ["exposure", "toe", "shoulder", "tone_mapping", "color_levels", "dither", "unused_a", "unused_b"]);
        let picture = Picture { exposure: 2.0, toe: 0.1, shoulder: 0.3, ..default() };
        let shown = FinalPicture { picture, tone_mapping: true, color_levels: 31.0, dither: false };
        assert_eq!(shader_numbers(&shown), [4.0, 0.1, 0.3, 1.0, 31.0, 0.0, 0.0, 0.0]);
    }

    #[test]
    fn the_volumes_and_the_camera_blend() {
        let none = PictureSettings::default();
        assert_eq!(final_picture([], &none, false), Picture::default(), "no Effect Volume: the engine's own");
        let level = PostProcessVolume { unbound: true, priority: -1.0, picture: PictureSettings { bloom: Some(1.0), exposure: Some(-1.0), ..default() }, ..default() };
        assert_eq!(final_picture([(&level, 1.0)], &none, false), Picture { bloom: 1.0, exposure: -1.0, ..default() });

        let volume = |priority: f32, picture: PictureSettings| PostProcessVolume { priority, picture, ..default() };
        let bright = volume(2.0, PictureSettings { exposure: Some(1.0), ..default() });
        let glowing = volume(0.0, PictureSettings { bloom: Some(3.0), exposure: Some(3.0), ..default() });
        // Half way in the one, wholly in the other, given in the wrong order.
        let inside = [(&bright, 0.5), (&glowing, 1.0), (&level, 1.0), (&bright, 0.0)];
        let shown = final_picture(inside, &none, false);
        assert_eq!((shown.bloom, shown.exposure), (3.0, 2.0), "lowest priority first, what's not set left");
        assert_eq!(shown.shoulder, Picture::default().shoulder, "nobody's: the engine's");
        let own = PictureSettings { exposure: Some(-2.0), ..default() };
        assert_eq!(final_picture(inside, &own, false).exposure, -2.0, "the camera's own last");

        // A placed Camera's picture, seen on a TV: without the Exposure of what's
        // everywhere, with the rest of it and what has a box.
        let shown = final_picture([(&level, 1.0)], &none, true);
        assert_eq!((shown.exposure, shown.bloom), (0.0, 1.0));
        assert_eq!(final_picture([(&level, 1.0), (&bright, 1.0)], &none, true).exposure, 1.0);

        // Out of range, or nonsense written by hand.
        let wild = volume(0.0, PictureSettings { shoulder: Some(7.0), bloom: Some(f32::NAN), toe: Some(-1.0), ..default() });
        let shown = final_picture([(&wild, 1.0)], &none, false);
        assert_eq!((shown.shoulder, shown.bloom, shown.toe), (1.0, Picture::default().bloom, 0.0));
    }

    /// An Effect Volume set to Everywhere with `picture`, under the others.
    fn everywhere(app: &mut App, picture: PictureSettings) -> Entity {
        let volume = PostProcessVolume { unbound: true, priority: -1.0, picture, ..default() };
        spawn_object(app.world_mut(), &LevelObjectData::new("Everywhere", Transform::IDENTITY, ObjectKind::PostProcessVolume(volume)))
    }

    fn app(method: LightingMethod) -> App {
        with_pictures(test_app(60.0), method)
    }

    fn with_pictures(mut app: App, method: LightingMethod) -> App {
        app.insert_resource(ActiveLightingMethod(method));
        app.add_systems(PostUpdate, update_pictures.after(TransformSystem::TransformPropagate));
        app.add_systems(OnExit(EngineMode::Playing), forget_camera_pictures.in_set(StopSet::Cleanup));
        app
    }

    fn player_settings(app: &mut App, change: impl FnOnce(&mut crate::settings::ScreenSettings)) {
        let mut settings = UserSettings::for_editor(&ProjectSettings::default());
        settings.choose(change);
        settings.apply();
        app.insert_resource(settings);
    }

    /// Whether the camera has ambient occlusion, with all that's drawn for it
    /// or with none of it.
    fn occludes(app: &App, view: Entity) -> bool {
        let view = app.world().entity(view);
        let has = [
            view.contains::<AmbientOcclusion>(),
            view.contains::<ScreenSpaceAmbientOcclusion>(),
            view.contains::<DepthPrepass>(),
            view.contains::<NormalPrepass>(),
        ];
        assert!(has == [true; 4] || has == [false; 4], "all or none: {has:?}");
        has[0]
    }

    #[test]
    fn per_pixel_cameras_get_ambient_occlusion_where_they_are() {
        let mut app = app(LightingMethod::PerPixel);
        let picture = PictureSettings { ambient_occlusion: Some(0.0), ..default() };
        let volume = PostProcessVolume { size: [4.0; 3], blend_radius: 0.0, picture, ..default() };
        let place = Transform::from_xyz(0.0, 0.0, -20.0);
        spawn_object(app.world_mut(), &LevelObjectData::new("Open Air", place, ObjectKind::PostProcessVolume(volume)));
        let view = app.world_mut().spawn(Camera3d::default()).id();
        let preview = app.world_mut().spawn((Camera3d::default(), IgnorePostProcessVolumes)).id();
        app.update();
        let normal = Picture::default();
        let drawn = AmbientOcclusion { intensity: normal.ambient_occlusion, radius: normal.occlusion_radius, quality: EffectQuality::Medium };
        assert!(occludes(&app, view) && !occludes(&app, preview), "a thumbnail is drawn as before");
        assert_eq!(app.world().get::<AmbientOcclusion>(view), Some(&drawn));

        // What's everywhere, then what the view is in, then the camera's own.
        everywhere(&mut app, PictureSettings { occlusion_radius: Some(2.0), ..default() });
        app.update();
        assert_eq!(app.world().get::<AmbientOcclusion>(view).unwrap().radius, 2.0);
        app.world_mut().get_mut::<Transform>(view).unwrap().translation.z = -20.0;
        app.update();
        assert!(!occludes(&app, view), "none there: nothing drawn for it");
        assert!(set_picture_value(app.world_mut(), view, PictureSetting::AmbientOcclusion, Some(3.0)));
        app.update();
        assert!(occludes(&app, view));
        assert_eq!(app.world().get::<AmbientOcclusion>(view).unwrap().intensity, 3.0);

        // The player's choice, and it goes without the other effects.
        player_settings(&mut app, |s| {
            (s.tone_mapping, s.bloom_quality, s.ambient_occlusion_quality) = (false, EffectQuality::Off, EffectQuality::High)
        });
        app.update();
        assert!(occludes(&app, view) && !app.world().get::<Camera>(view).unwrap().hdr);
        assert_eq!(app.world().get::<AmbientOcclusion>(view).unwrap().quality, EffectQuality::High);
        player_settings(&mut app, |s| s.ambient_occlusion_quality = EffectQuality::Off);
        app.update();
        assert!(!occludes(&app, view) && app.world().get::<Camera>(view).unwrap().hdr, "nor the others without it");

        // View modes that show numbers as colours, and back to per vertex.
        player_settings(&mut app, |_| {});
        app.update();
        assert!(occludes(&app, view));
        app.insert_resource(DrawMode::Unlit);
        app.update();
        assert!(!occludes(&app, view));
        app.insert_resource(DrawMode::LightingOnly);
        app.update();
        assert!(occludes(&app, view));
        app.insert_resource(ActiveLightingMethod(LightingMethod::PerVertex));
        app.update();
        assert!(!occludes(&app, view));
    }

    fn fog_of(app: &App, view: Entity) -> Option<VolumetricFog> {
        app.world().get::<VolumetricFog>(view).copied()
    }

    #[test]
    fn per_pixel_cameras_get_volumetric_fog_where_they_are() {
        let mut app = app(LightingMethod::PerPixel);
        let picture = PictureSettings { volumetric_fog: Some(0.2), fog_scattering: Some(0.5), ..default() };
        let volume = PostProcessVolume { size: [4.0; 3], blend_radius: 0.0, picture, ..default() };
        let place = Transform::from_xyz(0.0, 0.0, -20.0);
        spawn_object(app.world_mut(), &LevelObjectData::new("Steam", place, ObjectKind::PostProcessVolume(volume)));
        let view = app.world_mut().spawn((Camera3d::default(), Projection::default())).id();
        let flat = app.world_mut().spawn((Camera3d::default(), Projection::Orthographic(OrthographicProjection::default_3d()))).id();
        let preview = app.world_mut().spawn((Camera3d::default(), IgnorePostProcessVolumes)).id();
        app.world_mut().resource_mut::<NosEnvironment>().fog_enabled = false;
        app.update();
        assert!(fog_of(&app, view).is_none(), "clear air unless an Effect Volume says so");

        // What's everywhere, then what the view is in, then the camera's own.
        everywhere(&mut app, PictureSettings { volumetric_fog: Some(0.05), ..default() });
        app.update();
        let normal = Picture::default();
        let wanted = VolumetricFog {
            density: 0.05,
            brightness: normal.fog_brightness,
            scattering: normal.fog_scattering,
            sun_glow: 1.0,
            baked_glow: normal.fog_baked_light,
            reach: normal.fog_distance,
            quality: EffectQuality::Medium,
        };
        assert_eq!(fog_of(&app, view), Some(wanted));
        assert!(fog_of(&app, preview).is_none() && fog_of(&app, flat).is_none(), "nor a thumbnail, nor a flat view");
        app.world_mut().get_mut::<Transform>(view).unwrap().translation.z = -20.0;
        app.update();
        assert_eq!(fog_of(&app, view), Some(VolumetricFog { density: 0.2, scattering: 0.5, ..wanted }));
        assert!(set_picture_value(app.world_mut(), view, PictureSetting::VolumetricFog, Some(0.0)));
        app.update();
        assert!(fog_of(&app, view).is_none(), "cleared for this camera");
        assert!(set_picture_value(app.world_mut(), view, PictureSetting::VolumetricFog, None));
        app.world_mut().get_mut::<Transform>(view).unwrap().translation.z = 0.0;

        // No further than the distance fog shows anything.
        (app.world_mut().resource_mut::<NosEnvironment>().fog_enabled, app.world_mut().resource_mut::<NosEnvironment>().fog_end) = (true, 22.0);
        app.update();
        assert_eq!(fog_of(&app, view).unwrap().reach, 22.0);

        // The player's choice; it goes without the other effects, and the colour
        // levels still come last.
        player_settings(&mut app, |s| {
            (s.tone_mapping, s.bloom_quality, s.volumetric_fog_quality) = (false, EffectQuality::Off, EffectQuality::High)
        });
        app.update();
        assert_eq!(fog_of(&app, view).unwrap().quality, EffectQuality::High);
        let drawn = app.world().entity(view);
        assert!(drawn.get::<Camera>().unwrap().hdr && !drawn.contains::<Bloom>());
        assert!(!drawn.get::<FinalPicture>().unwrap().tone_mapping);
        assert!(!app.world().get::<Camera>(flat).unwrap().hdr, "one without fog is as it was");
        player_settings(&mut app, |s| {
            (s.tone_mapping, s.bloom_quality, s.volumetric_fog_quality) = (false, EffectQuality::Off, EffectQuality::Off)
        });
        app.update();
        assert!(fog_of(&app, view).is_none());
        assert!(!app.world().get::<Camera>(view).unwrap().hdr && app.world().get::<FinalPicture>(view).is_none(), "all of it gone");

        // View modes that show no fog or numbers as colours, Show > Fog, and
        // back to per vertex.
        player_settings(&mut app, |_| {});
        app.update();
        assert!(fog_of(&app, view).is_some());
        app.insert_resource(DrawMode::Unlit);
        app.update();
        assert!(fog_of(&app, view).is_none());
        app.insert_resource(DrawMode::Lit);
        app.insert_resource(ShowFlags { fog: false, ..default() });
        app.update();
        assert!(fog_of(&app, view).is_none());
        app.insert_resource(ShowFlags::default());
        app.update();
        assert!(fog_of(&app, view).is_some());
        app.insert_resource(ActiveLightingMethod(LightingMethod::PerVertex));
        app.update();
        assert!(fog_of(&app, view).is_none());
    }

    #[test]
    fn per_vertex_nothing_runs() {
        let mut app = app(LightingMethod::PerVertex);
        everywhere(&mut app, PictureSettings { bloom: Some(4.0), volumetric_fog: Some(0.5), ..default() });
        let view = app.world_mut().spawn(Camera3d::default()).id();
        app.update();
        assert!(!app.world().get::<Camera>(view).unwrap().hdr);
        assert!(app.world().get::<FinalPicture>(view).is_none() && app.world().get::<Bloom>(view).is_none());
        assert!(!occludes(&app, view), "nor ambient occlusion, nor what it looks at");
        assert!(fog_of(&app, view).is_none());
    }

    #[test]
    fn per_pixel_cameras_get_their_picture_where_they_are() {
        let mut app = app(LightingMethod::PerPixel);
        let volume = PostProcessVolume { size: [4.0; 3], picture: PictureSettings { bloom: Some(0.0), exposure: Some(1.0), ..default() }, ..default() };
        let place = Transform::from_xyz(0.0, 0.0, -20.0);
        spawn_object(app.world_mut(), &LevelObjectData::new("Dark Room", place, ObjectKind::PostProcessVolume(volume)));
        let view = app.world_mut().spawn(Camera3d::default()).id();
        let preview = app.world_mut().spawn((Camera3d::default(), IgnorePostProcessVolumes)).id();
        app.update();
        assert!(app.world().get::<Camera>(view).unwrap().hdr);
        assert_eq!(app.world().get::<FinalPicture>(view).unwrap().picture, Picture::default());
        assert_eq!(app.world().get::<Bloom>(view).unwrap().max_mip_dimension, 512);
        assert!(!app.world().get::<Camera>(preview).unwrap().hdr, "a thumbnail is drawn as before");
        // Nothing changed: nothing written again.
        let tick = app.world().entity(view).get_ref::<Camera>().unwrap().last_changed();
        app.update();
        assert_eq!(app.world().entity(view).get_ref::<Camera>().unwrap().last_changed(), tick);

        app.world_mut().get_mut::<Transform>(view).unwrap().translation.z = -20.0;
        app.update();
        let shown = *app.world().get::<FinalPicture>(view).unwrap();
        assert_eq!((shown.picture.exposure, shown.picture.bloom), (1.0, 0.0), "in the volume");
        assert!(app.world().get::<Bloom>(view).is_none(), "no bloom: none drawn");

        // The player's choices.
        player_settings(&mut app, |s| s.bloom_quality = EffectQuality::Off);
        app.update();
        assert!(app.world().get::<Camera>(view).unwrap().hdr && app.world().get::<FinalPicture>(view).unwrap().tone_mapping);
        player_settings(&mut app, |s| s.tone_mapping = false);
        app.update();
        assert!(!app.world().get::<FinalPicture>(view).unwrap().tone_mapping);
        player_settings(&mut app, |s| (s.tone_mapping, s.bloom_quality) = (false, EffectQuality::Off));
        app.update();
        assert!(!app.world().get::<Camera>(view).unwrap().hdr, "both off: drawn as before there were any");
        assert!(app.world().get::<FinalPicture>(view).is_none());

        // View modes that show numbers as colours show them as they are.
        player_settings(&mut app, |_| {});
        app.insert_resource(DrawMode::LightComplexity);
        app.update();
        assert!(!app.world().get::<Camera>(view).unwrap().hdr);
        app.insert_resource(DrawMode::Lit);
        app.update();
        assert!(app.world().get::<Camera>(view).unwrap().hdr);

        // Back to per vertex: nothing left.
        app.insert_resource(ActiveLightingMethod(LightingMethod::PerVertex));
        app.update();
        assert!(!app.world().get::<Camera>(view).unwrap().hdr && app.world().get::<FinalPicture>(view).is_none());
    }

    #[test]
    fn a_placed_cameras_lens_gets_what_code_set_on_the_camera_until_play_stops() {
        let mut app = app(LightingMethod::PerPixel);
        let data = LevelObjectData::new("Hall Camera", Transform::IDENTITY, ObjectKind::Camera(default()));
        let camera = spawn_object(app.world_mut(), &data);
        let lens = app.world_mut().spawn((Camera3d::default(), ChildOf(camera))).id();
        app.world_mut().resource_mut::<NextState<EngineMode>>().set(EngineMode::Playing);
        app.update();
        assert!(set_picture_value(app.world_mut(), camera, PictureSetting::Exposure, Some(-2.0)));
        app.update();
        let exposure = |app: &App| app.world().get::<FinalPicture>(lens).unwrap().picture.exposure;
        assert_eq!(exposure(&app), -2.0);
        assert_eq!(picture_value(app.world_mut(), camera, PictureSetting::Exposure), -2.0);
        app.world_mut().resource_mut::<NextState<EngineMode>>().set(EngineMode::Editing);
        app.update();
        app.update();
        assert!(app.world().get::<CameraPicture>(camera).is_none());
        assert_eq!(exposure(&app), 0.0);
    }

    /// The Exposure of what's everywhere is on the TV when it's looked at, not
    /// also in the camera's picture it shows; what's about that camera's own
    /// picture is.
    #[test]
    fn a_tv_is_exposed_once() {
        let mut app = with_pictures(test_app_with(60.0, crate::cctv::CctvPlugin), LightingMethod::PerPixel);
        everywhere(&mut app, PictureSettings { exposure: Some(1.0), bloom: Some(2.0), ..default() });
        let tv = ObjectKind::Tv { video: None, camera: Some("Hall Camera".into()) };
        spawn_object(app.world_mut(), &LevelObjectData::new("Monitor", Transform::IDENTITY, tv));
        let far = Transform::from_xyz(0.0, 0.0, 50.0);
        let camera = spawn_object(app.world_mut(), &LevelObjectData::new("Hall Camera", far, ObjectKind::Camera(default())));
        let view = app.world_mut().spawn(Camera3d::default()).id();
        app.update();
        app.update();
        let lens = app.world_mut().query_filtered::<Entity, With<Lens>>().single(app.world()).unwrap();
        let shown = |app: &App, of: Entity| app.world().get::<FinalPicture>(of).unwrap().picture;
        assert_eq!((shown(&app, view).exposure, shown(&app, lens).exposure), (1.0, 0.0));
        assert_eq!(shown(&app, lens).bloom, 2.0, "the rest of what's everywhere as any view's");
        for (of, exposure) in [(view, 1.0), (camera, 0.0), (lens, 0.0)] {
            assert_eq!(picture_value(app.world_mut(), of, PictureSetting::Exposure), exposure);
        }

        let picture = PictureSettings { exposure: Some(2.0), ..default() };
        let volume = PostProcessVolume { size: [4.0; 3], picture, ..default() };
        spawn_object(app.world_mut(), &LevelObjectData::new("Dark Hall", far, ObjectKind::PostProcessVolume(volume)));
        app.update();
        app.update();
        assert_eq!(shown(&app, lens).exposure, 2.0, "an Effect Volume's where the camera is");
        assert!(set_picture_value(app.world_mut(), camera, PictureSetting::Exposure, Some(-1.0)));
        app.update();
        assert_eq!(shown(&app, lens).exposure, -1.0, "its own");
    }

    #[test]
    fn blooms_threshold_is_what_is_seen_and_its_picture_no_bigger_than_the_cameras() {
        let picture = Picture { exposure: 1.0, bloom_threshold: 1.0, ..default() };
        let set = bloom(&picture, true, EffectQuality::High, 1080).unwrap();
        assert_eq!((set.prefilter.threshold, set.max_mip_dimension), (0.5, 1024), "twice as bright: half the light glows");
        let set = bloom(&picture, false, EffectQuality::High, 144).unwrap();
        assert_eq!((set.prefilter.threshold, set.max_mip_dimension), (1.0, 144), "no exposure without tone mapping");
        assert!(bloom(&picture, true, EffectQuality::Off, 1080).is_none());
        assert!(bloom(&Picture { bloom: 0.0, ..picture }, true, EffectQuality::High, 1080).is_none());
        for (index, quality) in EffectQuality::ALL.into_iter().enumerate() {
            assert_eq!(quality.index() as usize, index);
            assert_eq!(EffectQuality::from_index(index as u32), Some(quality));
        }
        for (index, setting) in PictureSetting::ALL.into_iter().enumerate() {
            assert_eq!(setting as usize, index, "C++'s number");
        }
    }
}
