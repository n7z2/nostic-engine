//! The Lighting Method (rule 6): how placed lights light surfaces, chosen like
//! Unreal's lighting methods in Project Settings > Rendering.
//!
//! * **Per-vertex lighting**, the default: the PS2 way. Light is baked into the
//!   static meshes' vertex colours ([`crate::bake`]), moving things get the baked
//!   light where they stand ([`crate::object_light`]), and up to eight dynamic
//!   lights and one spot light are added by [`NosMaterial`](super::NosMaterial)'s
//!   vertex shader.
//! * **Per-pixel lighting**: real-time lights, as Unreal 4's dynamic lighting.
//!   Every placed light, the flashlight ([`NosSpotLight`]), the level's sun and
//!   its ambient light become Bevy's own lights (`PointLight`, `SpotLight`,
//!   `DirectionalLight`, `AmbientLight`), and [`NosMaterial`](super::NosMaterial)
//!   lights each pixel with them (Bevy's physically based lighting), with the
//!   same textures, their sharp filtering, fog and colour levels, and a model's
//!   normal and roughness / metal maps. A tube light is a row of lights along
//!   its length ([`TubeLightPart`]), shadowed from its middle
//!   ([`tube_shadow_light`]). Lights whose Shadows are on, the sun too
//!   ([`NosEnvironment::sun_shadows`]: cascaded shadow maps), cast real-time
//!   shadows, drawn as the project's [`ShadowQuality`] says, from every object
//!   that doesn't say otherwise ([`CastsNoShadow`]); cut-outs cast cut-out
//!   shadows (`nos_cutout_shadow.wgsl`).
//!
//! The method in use ([`ActiveLightingMethod`]) is the project's
//! ([`ProjectRendering::lighting_method`](crate::project::ProjectRendering)),
//! unless the level has its own (Level Settings,
//! [`NosEnvironment::lighting_method`]), unless something shows the other one
//! for a while to compare ([`LightingMethodOverride`]: the editor's viewport).
//! Only that method runs: in per-pixel there is no bake, no per-vertex light
//! and no light for moving things; in per-vertex there are no real-time lights.
//! The same level and the same placed lights work in both.

use std::f32::consts::PI;

use bevy::{
    pbr::{
        check_views_lights_need_specialization, prepare_lights, specialize_shadows, CascadeShadowConfig, CascadeShadowConfigBuilder,
        DirectionalLightShadowMap, NotShadowCaster, PointLightShadowMap, ShadowFilteringMethod,
    },
    prelude::*,
    render::{camera::Exposure, Render, RenderApp, RenderSet},
};
use serde::{Deserialize, Serialize};

use super::{
    clamp_bulb_size, clamp_shadow_offset, clamp_shadow_offset_on_slopes,
    draw_mode::{DrawMode, ShowFlags},
    fog_wall,
    time_of_day::EnvironmentNow,
    LightHidden, NosEnvironment, NosMaterial, NosPointLight, NosSpotLight, SHADOW_OFFSET, SHADOW_OFFSET_ON_SLOPES, SPOT_SHADOW_OFFSET,
    SPOT_SHADOW_OFFSET_ON_SLOPES,
};
use crate::{project::ProjectSettings, shadows::Effect};

/// How placed lights light surfaces (rule 6). Unreal: Project Settings >
/// Rendering's lighting methods, overridden per level.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, Reflect)]
pub enum LightingMethod {
    /// Lit at the corners of triangles and blended between them, with baked
    /// light and shadows: the PS2 way.
    #[default]
    PerVertex,
    /// Lit at each pixel by real-time lights.
    PerPixel,
}

impl LightingMethod {
    pub const ALL: [LightingMethod; 2] = [LightingMethod::PerVertex, LightingMethod::PerPixel];

    /// The name shown in the editor: a technical name, never an engine's
    /// brand name (rule 6).
    pub fn name(self) -> &'static str {
        match self {
            LightingMethod::PerVertex => "Per-vertex lighting",
            LightingMethod::PerPixel => "Per-pixel lighting",
        }
    }

    /// From its name or a short form, case, spaces and dashes ignored:
    /// "per-pixel", "PerPixel", "Per-pixel lighting".
    pub fn from_name(name: &str) -> Option<Self> {
        let plain: String = name.chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_lowercase();
        let plain = plain.trim_end_matches("lighting");
        match plain {
            "pervertex" | "vertex" => Some(LightingMethod::PerVertex),
            "perpixel" | "pixel" => Some(LightingMethod::PerPixel),
            _ => None,
        }
    }
}

/// How real-time shadows are drawn when lit per pixel: Project Settings >
/// Rendering > Shadow Quality (Unreal: the shadow quality scalability group and
/// `r.Shadow.MaxResolution`; Unity: Quality > Shadow Resolution). Which lights
/// cast them is each light's own Shadows switch. Per-vertex lighting's baked
/// shadows don't change with it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, Reflect)]
pub enum ShadowQuality {
    /// No real-time shadows: light goes through walls, the cheapest.
    Off,
    /// Small shadow maps with hard edges whatever a light's Bulb size, the sun's
    /// only near the camera.
    Low,
    /// Bevy's own sizes, soft edges.
    #[default]
    Medium,
    /// Point lights' twice the detail of Medium (four times the memory), the
    /// sun's reaching furthest.
    High,
}

impl ShadowQuality {
    pub const ALL: [ShadowQuality; 4] = [ShadowQuality::Off, ShadowQuality::Low, ShadowQuality::Medium, ShadowQuality::High];

    /// The name shown in the editor.
    pub fn name(self) -> &'static str {
        match self {
            ShadowQuality::Off => "Off",
            ShadowQuality::Low => "Low",
            ShadowQuality::Medium => "Medium",
            ShadowQuality::High => "High",
        }
    }

    /// Whether lights cast real-time shadows at all.
    pub fn casts(self) -> bool {
        self != ShadowQuality::Off
    }

    /// Pixels along each side of the six pictures of a point light's shadow
    /// map (a cube map): 512, 1024 (Bevy's default) or 2048.
    pub fn point_map_size(self) -> usize {
        match self {
            ShadowQuality::Off | ShadowQuality::Low => 512,
            ShadowQuality::Medium => 1024,
            ShadowQuality::High => 2048,
        }
    }

    /// Pixels along each side of a spot light's shadow map and of each of the
    /// sun's cascades (Bevy has one size for both): 1024, or 2048 (Bevy's
    /// default, and Unreal's highest) from Medium up.
    pub fn spot_map_size(self) -> usize {
        (self.point_map_size() * 2).min(2048)
    }

    /// How many shadow maps the sun has, each reaching [`SUN_CASCADE_STEP`]
    /// times further than the one before (Unreal: `r.Shadow.CSM.MaxCascades`).
    pub fn sun_cascades(self) -> usize {
        match self {
            ShadowQuality::Off | ShadowQuality::Low => 2,
            ShadowQuality::Medium => 3,
            ShadowQuality::High => 4,
        }
    }

    /// How far from the camera the sun's shadows reach, in metres (Unreal: the
    /// sun's Dynamic Shadow Distance × `r.Shadow.DistanceScale`).
    pub fn sun_distance(self) -> f32 {
        match self {
            ShadowQuality::Off | ShadowQuality::Low => 40.0,
            ShadowQuality::Medium => 80.0,
            ShadowQuality::High => 150.0,
        }
    }

    /// How a shadow's edge is smoothed: Low reads the shadow map once
    /// (hard, stair-stepped edges), the others blur it (Bevy's default).
    pub fn filtering(self) -> ShadowFilteringMethod {
        match self {
            ShadowQuality::Off | ShadowQuality::Low => ShadowFilteringMethod::Hardware2x2,
            ShadowQuality::Medium | ShadowQuality::High => ShadowFilteringMethod::Gaussian,
        }
    }
}

/// A Lighting Method shown for a while over the level's and the project's, to
/// compare without changing either (the editor's viewport: View Mode >
/// Lighting Method). `None`: as they say.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LightingMethodOverride(pub Option<LightingMethod>);

/// The Lighting Method in use this frame: [`LightingMethodOverride`], else the
/// level's, else the project's ([`lighting_method_in_use`]).
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ActiveLightingMethod(pub LightingMethod);

/// Which method lights the picture: what's shown over everything to compare,
/// else the level's own, else the project's.
pub fn lighting_method_in_use(
    project: LightingMethod,
    level: Option<LightingMethod>,
    shown: Option<LightingMethod>,
) -> LightingMethod {
    shown.or(level).unwrap_or(project)
}

/// Run condition: the picture is lit per pixel.
pub fn per_pixel(method: Option<Res<ActiveLightingMethod>>) -> bool {
    method.is_some_and(|m| m.0 == LightingMethod::PerPixel)
}

/// Run condition: the picture is lit per vertex (also when nothing says).
pub fn per_vertex(method: Option<Res<ActiveLightingMethod>>) -> bool {
    !per_pixel(method)
}

/// When the picture's lighting method is chosen each frame ([`ActiveLightingMethod`]):
/// set [`LightingMethodOverride`] before it.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct ChooseLightingMethod;

/// When our lights are made Bevy's real-time lights each frame, lit per pixel:
/// mark a light [`InLightmaps`] before it.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct RealTimeLights;

/// A light whose light is all baked: the level's lightmaps and light probes hold
/// it ([`crate::lightmap`], which puts this on and takes it off). Lit per pixel it
/// has no real-time light, so no shadow map either, as Unreal's Static lights:
/// what moves takes its light from the probes. `version`: of the lightmaps that
/// hold it.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct InLightmaps {
    pub(crate) version: u32,
}

/// Whether the level's sun or moon is baked into its lightmaps, lit per pixel
/// ([`crate::lightmap`] says): `lightmaps`, they hold a sun's light and the
/// level's is Baked or Both (even changed since: then they're as last baked
/// until baked again), so the real-time sun gives what has a lightmap no
/// diffuse light (only its shiny spots), never lighting it twice; `probes`, a
/// Baked one's own light is in the light probes too, as it is now, so it has no
/// real-time light at all, as Unreal's Static directional light: what moves
/// takes it from the probes and casts no shadow in it, and volumetric fog takes
/// it from them. `version`: of the lightmaps that hold it.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SunInLightmaps {
    pub lightmaps: bool,
    pub probes: bool,
    pub(crate) version: u32,
}

pub struct LightingMethodPlugin;

impl Plugin for LightingMethodPlugin {
    fn build(&self, app: &mut App) {
        let project = app.world().get_resource::<ProjectSettings>().map_or_else(default, |p| p.rendering.lighting_method);
        app.init_resource::<LightingMethodOverride>()
            .insert_resource(ActiveLightingMethod(project))
            .init_resource::<AmbientBefore>()
            .register_type::<LightingMethod>()
            .register_type::<ShadowQuality>()
            .add_systems(
                Update,
                (
                    choose_lighting_method.in_set(ChooseLightingMethod),
                    ((light_per_pixel, light_tubes_per_pixel).in_set(RealTimeLights), follow_shadow_quality, cast_shadows_as_told)
                        .run_if(per_pixel),
                    end_per_pixel_lights.run_if(per_vertex),
                )
                    .chain(),
            );
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else { return };
        // Bevy 0.16 looks which shadows are to be drawn before it has made a new
        // view's: its first picture had none at all, a flash of light at each cut
        // to a new camera. Looked at again once they're made.
        render_app.add_systems(
            Render,
            check_views_lights_need_specialization
                .in_set(RenderSet::ManageViews)
                .after(prepare_lights)
                .before(specialize_shadows::<NosMaterial>)
                .before(specialize_shadows::<StandardMaterial>),
        );
    }
}

fn choose_lighting_method(
    project: Option<Res<ProjectSettings>>,
    env: Res<NosEnvironment>,
    shown: Res<LightingMethodOverride>,
    mut active: ResMut<ActiveLightingMethod>,
) {
    let project = project.map_or_else(default, |p| p.rendering.lighting_method);
    active.set_if_neq(ActiveLightingMethod(lighting_method_in_use(project, env.lighting_method, shown.0)));
}

// ---------------------------------------------------------------------------
// Our lights as Bevy's
// ---------------------------------------------------------------------------

/// What Bevy's lights go through on their way to the picture: the cameras'
/// exposure (Bevy's default, which every camera of the engine has). Bevy's
/// lights are in lumens and lux; ours multiply a surface's colour.
fn exposure() -> f32 {
    Exposure::default().exposure()
}

/// How much of the surface's colour Bevy's ambient light gives back: its
/// `EnvBRDFApprox` for a fully rough surface (0.452, whichever way it's seen).
pub(super) const AMBIENT_SHARE: f32 = 0.452;

/// Lit per pixel, the share of each placed light that comes back from the room
/// around it, whichever way a surface faces: a stand-in for the light bounced
/// off walls and floors that per-vertex lighting's bake works out (one bounce,
/// [`crate::bake`]) and real-time lights don't. Without it, whatever faces away
/// from a lamp is black (the front of a sofa under a sign on the wall). Unreal
/// gives such light from Lumen or baked indirect light; Bevy has neither
/// without a bake, so the shader adds it ([`bounced_light`]). Point lights only:
/// a spot's bounce is where its beam lands, not around it. Fades with distance
/// as ours do, so the same in both methods, and times the light's own Bounce
/// ([`NosPointLight::bounce`]).
pub const BOUNCED_LIGHT: f32 = 0.2;

/// How much light a surface gets back from the room at `distance` from one of
/// Bevy's point lights of `lumens` and `range`, as the per-pixel shader works it
/// out from the light's own numbers (colour × lumens / 4π, and 1 / range²):
/// [`BOUNCED_LIGHT`] of ours (intensity × (1 - distance / range)²), the light a
/// white surface facing ours gets.
pub fn bounced_light(lumens: f32, range: f32, distance: f32) -> f32 {
    let (candela, inverse_square_range) = (lumens / (4.0 * PI), 1.0 / (range * range));
    let fade = (1.0 - distance * inverse_square_range.sqrt()).max(0.0);
    // Ours a third of the way out is 4/9 of its intensity; Bevy's there is
    // candela / (π (range / 3)²) through the exposure ([`lumens`]): 81/4.
    BOUNCED_LIGHT * candela / PI * fade * fade * inverse_square_range * (81.0 / 4.0) * exposure()
}

/// Lumens of a Bevy light that lights a surface about as one of ours of
/// `intensity` and `range` does. Ours fade as (1 - distance / range)², Bevy's as
/// 1 / distance², so they're matched a third of the way out: nearer, Bevy's is
/// brighter, further dimmer, as a real lamp is.
pub fn lumens(intensity: f32, range: f32) -> f32 {
    let at = range / 3.0;
    let ours = (1.0 - at / range).powi(2);
    // Bevy: colour × (1 / π) × lumens / (4π) / distance² × exposure.
    intensity * ours * 4.0 * PI * PI * at * at / exposure()
}

/// What Bevy's light of `range` is multiplied by `distance` from it to fade
/// evenly, as ours lit per vertex does, (1 - distance / range)²
/// ([`NosPointLight::fades_evenly`]): as bright as it was a third of the way out
/// ([`lumens`]), no longer brighter and brighter nearer by. As `even_fade` in
/// `nos_vertex_lit.wgsl`; the volumetric fog's light fades so too.
///
/// Bevy's is (1 - s²)² / distance², `s` being distance² / range²; the (1 -
/// distance / range)² in it is divided out, so it holds up to the range. A Fade
/// `curve` ([`NosPointLight::fade_curve`]) other than the usual
/// [`FADE_CURVE`](super::FADE_CURVE) is raised to on top.
pub fn even_fade(range: f32, distance: f32, curve: f32) -> f32 {
    let share = (distance / range).powi(2).min(1.0);
    let curved = (1.0 - share.sqrt()).max(1e-4).powf(curve - super::FADE_CURVE);
    81.0 / 4.0 * share / ((1.0 + share.sqrt()) * (1.0 + share)).powi(2) * curved
}

/// Lux of Bevy's sun lighting a surface facing it as ours of `intensity` does.
pub fn sun_lux(intensity: f32) -> f32 {
    intensity * PI / exposure()
}

/// Bevy's ambient brightness for ours of `intensity`.
pub fn ambient_brightness(intensity: f32) -> f32 {
    intensity / (AMBIENT_SHARE * exposure())
}

/// How far apart the lights of a tube light are, about, when lit per pixel.
pub const TUBE_LIGHT_SPACING: f32 = 0.25;
/// The most lights a tube light is made of when lit per pixel.
pub const MAX_TUBE_LIGHT_PARTS: usize = 12;

/// How many real-time lights stand in for a tube light `length` metres long:
/// one every [`TUBE_LIGHT_SPACING`] or so, at least one, at most
/// [`MAX_TUBE_LIGHT_PARTS`]. Unreal lights a point light with a Source Length
/// as one capsule-shaped light; Bevy has none, so a row of them.
pub fn tube_light_parts(length: f32) -> usize {
    let count = (length.max(0.0) / TUBE_LIGHT_SPACING).ceil();
    (count as usize).clamp(1, MAX_TUBE_LIGHT_PARTS)
}

/// Where part `index` of `parts` sits along a tube `length` long, from its
/// middle: in the middle of its share of the tube.
pub fn tube_light_part_offset(length: f32, parts: usize, index: usize) -> f32 {
    let share = length / parts.max(1) as f32;
    -length / 2.0 + share * (index as f32 + 0.5)
}

/// What's the same in a placed light and one from game code of how big its bulb is
/// and where its shadows start, as Bevy's lights take it.
struct BulbAndOffsets {
    /// From the bulb's middle to its edge.
    radius: f32,
    offset: f32,
    on_slopes: f32,
}

impl BulbAndOffsets {
    fn of_point(light: &NosPointLight) -> Self {
        let (offset, on_slopes) = match light.angle {
            None => (SHADOW_OFFSET, SHADOW_OFFSET_ON_SLOPES),
            Some(_) => (SPOT_SHADOW_OFFSET, SPOT_SHADOW_OFFSET_ON_SLOPES),
        };
        Self::new(light.bulb_size, (light.shadow_offset, offset), (light.shadow_offset_on_slopes, on_slopes))
    }

    fn of_spot(light: &NosSpotLight) -> Self {
        let (offset, on_slopes) = (SPOT_SHADOW_OFFSET, SPOT_SHADOW_OFFSET_ON_SLOPES);
        Self::new(light.bulb_size, (light.shadow_offset, offset), (light.shadow_offset_on_slopes, on_slopes))
    }

    /// Each offset with its kind of light's usual one. Never below 0: that's a
    /// tube's key ([`tube_shadow_key`]).
    fn new(bulb_size: f32, (offset, usual): (f32, f32), (on_slopes, usual_on_slopes): (f32, f32)) -> Self {
        Self {
            radius: clamp_bulb_size(bulb_size) / 2.0,
            offset: clamp_shadow_offset(offset, usual),
            on_slopes: clamp_shadow_offset_on_slopes(on_slopes, usual_on_slopes),
        }
    }
}

/// Whether a light casts real-time shadows: its Shadows are on, it's shown and
/// `quality` draws any (a light switched off draws no shadow maps).
fn casts_shadows(light: &NosPointLight, hidden: bool, quality: ShadowQuality) -> bool {
    light.shadows && !hidden && quality.casts()
}

/// Ours as Bevy's: a spot if it has an angle, else a point; `share` of its
/// light (a part of a tube light), as big as that part's piece of the tube, or
/// as its bulb where that's bigger.
/// It casts shadows as [`casts_shadows`] says, except a part of a tube light,
/// which casts none of its own: with `tube` (its tube's [`tube_shadow_key`])
/// it's shadowed by its tube's [`tube_shadow_light`], which the per-pixel
/// shader finds by that key.
fn real_time_light(light: &NosPointLight, hidden: bool, share: usize, quality: ShadowQuality, tube: Option<f32>) -> RealTimeLight {
    let share = share.max(1);
    let intensity = if hidden { 0.0 } else { lumens(light.intensity, light.range) / share as f32 };
    let look = BulbAndOffsets::of_point(light);
    let radius = (light.length / share as f32 / 2.0).max(look.radius);
    let shadows = share == 1 && casts_shadows(light, hidden, quality);
    match light.angle {
        None => {
            let mut point = PointLight {
                color: light.shining_colour(),
                intensity,
                range: light.range,
                radius,
                shadows_enabled: shadows,
                shadow_depth_bias: look.offset,
                shadow_normal_bias: look.on_slopes,
                // See [`spot`].
                affects_lightmapped_mesh_diffuse: !light.fades_evenly,
                ..default()
            };
            if let Some(key) = tube {
                point.shadow_depth_bias = -key;
            }
            RealTimeLight::Point(point)
        }
        Some(angle) => {
            let mut spot = spot(light.shining_colour(), intensity, light.range, angle, shadows, light.fades_evenly, look);
            if let Some(key) = tube {
                spot.shadow_depth_bias = -key;
            }
            RealTimeLight::Spot(spot)
        }
    }
}

/// How the per-pixel shader tells which tube light a part of a row belongs
/// to: a whole number of its own for each tube light (from its entity), 1 or
/// more. The tube's [`tube_shadow_light`] carries it as its radius (it gives no
/// light, so its size changes nothing), each part as a negative shadow depth
/// bias (a part casts no shadow of its own, so the bias isn't otherwise used).
/// Read by `tube_shadow_of` in `nos_vertex_lit.wgsl`.
///
/// This leans on Bevy 0.16's insides: a light's radius only goes to its
/// `soft_shadow_size` when soft shadows are on (we don't turn them on; what's
/// written there for a Bulb size is `light_settings.rs`'s), and an
/// unshadowed light's bias is passed through unused. Recheck both when Bevy is
/// upgraded.
pub fn tube_shadow_key(light: Entity) -> f32 {
    // Whole numbers below 2^24 are exact in an f32.
    (light.index() % ((1 << 24) - 1) + 1) as f32
}

/// Per pixel, the light a tube light casts its shadows from, for the whole row
/// of its parts: a light at its middle that gives none of its own, as Unreal
/// shadows a light with a Source Length from its middle. One shadow map for
/// the tube, not one per part (six pictures apiece for up to
/// [`MAX_TUBE_LIGHT_PARTS`]). It reaches as far as the tube's ends do, so every
/// part's light finds it. `None` when the tube casts no shadows
/// ([`casts_shadows`]).
fn tube_shadow_light(light: &NosPointLight, hidden: bool, quality: ShadowQuality, key: f32) -> Option<RealTimeLight> {
    if !casts_shadows(light, hidden, quality) {
        return None;
    }
    let range = light.range + light.length / 2.0;
    let look = BulbAndOffsets { radius: key, ..BulbAndOffsets::of_point(light) };
    Some(match light.angle {
        None => RealTimeLight::Point(PointLight {
            color: Color::BLACK,
            intensity: 0.0,
            range,
            radius: look.radius,
            shadows_enabled: true,
            shadow_depth_bias: look.offset,
            shadow_normal_bias: look.on_slopes,
            ..default()
        }),
        Some(angle) => RealTimeLight::Spot(spot(Color::BLACK, 0.0, range, angle, true, false, look)),
    })
}

/// A Bevy spot light with a soft edge, as ours: full from the middle to about
/// half its angle.
///
/// One that `fades_evenly` is told to our shaders by Bevy's switch for light on
/// lightmapped things: we have no lightmaps, and it's the only free one a light
/// takes to the graphics card. Recheck when Bevy is upgraded.
fn spot(color: Color, intensity: f32, range: f32, angle: f32, shadows: bool, fades_evenly: bool, look: BulbAndOffsets) -> SpotLight {
    let outer = angle.to_radians().clamp(0.0, PI / 2.0);
    SpotLight {
        color,
        intensity,
        range,
        outer_angle: outer,
        inner_angle: outer * 0.5,
        radius: look.radius,
        shadows_enabled: shadows,
        shadow_depth_bias: look.offset,
        shadow_normal_bias: look.on_slopes,
        affects_lightmapped_mesh_diffuse: !fades_evenly,
        ..default()
    }
}

enum RealTimeLight {
    Point(PointLight),
    Spot(SpotLight),
}

fn same_point(a: &PointLight, b: &PointLight) -> bool {
    a.color == b.color
        && a.intensity == b.intensity
        && a.range == b.range
        && a.radius == b.radius
        && a.shadows_enabled == b.shadows_enabled
        && a.shadow_depth_bias == b.shadow_depth_bias
        && a.shadow_normal_bias == b.shadow_normal_bias
        && a.affects_lightmapped_mesh_diffuse == b.affects_lightmapped_mesh_diffuse
}

fn same_spot(a: &SpotLight, b: &SpotLight) -> bool {
    a.color == b.color
        && a.intensity == b.intensity
        && a.range == b.range
        && a.radius == b.radius
        && a.outer_angle == b.outer_angle
        && a.inner_angle == b.inner_angle
        && a.shadows_enabled == b.shadows_enabled
        && a.shadow_depth_bias == b.shadow_depth_bias
        && a.shadow_normal_bias == b.shadow_normal_bias
        && a.affects_lightmapped_mesh_diffuse == b.affects_lightmapped_mesh_diffuse
}

/// The project's shadow quality (Medium without a project).
fn shadow_quality(project: Option<&ProjectSettings>) -> ShadowQuality {
    project.map_or_else(default, |p| p.rendering.shadow_quality)
}

/// The level's sun as a real-time light, made while lighting per pixel.
#[derive(Component)]
pub struct PerPixelSun;

/// One of the row of real-time lights a tube light ([`NosPointLight`] with a
/// `length`) is made of while lit per pixel: it follows `light`, `index` from
/// one end. Not an object of the level ([`Effect`]); gone with the light, or
/// when lit per vertex.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
#[require(Effect)]
pub struct TubeLightPart {
    pub light: Entity,
    pub index: usize,
}

/// Bevy's ambient light from before per-pixel lighting, put back after.
#[derive(Resource, Default)]
struct AmbientBefore(Option<AmbientLight>);

/// How many times further each of the sun's shadow maps reaches than the one
/// before (Unreal: Cascade Distribution Exponent, also 3).
pub const SUN_CASCADE_STEP: f32 = 3.0;

/// The least the sun's shadows reach, however near the fog closes in: its first
/// shadow map has to end past the camera's near edge.
const LEAST_SUN_DISTANCE: f32 = 10.0;

/// Where each of the sun's shadow maps ends, in metres from the camera. They
/// reach as far as `quality` says, but not past where the fog hides everything
/// (`fog_end`, when fog shows): there they'd be drawn for nothing, and nearer
/// they're sharper.
fn sun_cascades(quality: ShadowQuality, fog_end: Option<f32>) -> CascadeShadowConfig {
    let reach = quality.sun_distance();
    let distance = fog_end.map_or(reach, |fog| reach.min(fog)).max(LEAST_SUN_DISTANCE);
    let count = quality.sun_cascades();
    CascadeShadowConfigBuilder {
        num_cascades: count,
        maximum_distance: distance,
        first_cascade_far_bound: distance / SUN_CASCADE_STEP.powi(count as i32 - 1),
        ..default()
    }
    .build()
}

/// The sun shining along `direction`.
fn sun_transform(direction: Vec3) -> Transform {
    let direction = direction.try_normalize().unwrap_or(Vec3::NEG_Y);
    let up = if direction.cross(Vec3::Y).length_squared() < 1e-6 { Vec3::Z } else { Vec3::Y };
    Transform::IDENTITY.looking_to(direction, up)
}

/// Per-pixel lighting: every light of ours as a Bevy light on the same object,
/// kept up with them (colour, brightness, range, angle, switched off), but one
/// whose light is all baked ([`InLightmaps`]); the level's sun and ambient light
/// as Bevy's, but a sun whose light is baked ([`SunInLightmaps`]).
#[allow(clippy::type_complexity)]
fn light_per_pixel(
    mut commands: Commands,
    env: EnvironmentNow,
    (draw, show): (Option<Res<DrawMode>>, Option<Res<ShowFlags>>),
    project: Option<Res<ProjectSettings>>,
    lamps: Query<(Entity, &NosPointLight, Has<LightHidden>, Option<&PointLight>, Option<&SpotLight>, Has<InLightmaps>)>,
    spots: Query<(Entity, &NosSpotLight, Has<LightHidden>, Option<&SpotLight>), Without<NosPointLight>>,
    mut suns: Query<(Entity, &mut DirectionalLight, &mut Transform, &mut CascadeShadowConfig), With<PerPixelSun>>,
    ambient: Option<ResMut<AmbientLight>>,
    mut before: ResMut<AmbientBefore>,
    sun_baked: Option<Res<SunInLightmaps>>,
) {
    let quality = shadow_quality(project.as_deref());
    for (entity, light, hidden, point, spot_now, baked) in &lamps {
        let wanted = if baked {
            None
        } else if tube_light_parts(light.length) > 1 {
            // A row of lights instead ([`light_tubes_per_pixel`]); this one
            // only casts their shadows.
            tube_shadow_light(light, hidden, quality, tube_shadow_key(entity))
        } else {
            Some(real_time_light(light, hidden, 1, quality, None))
        };
        match wanted {
            Some(RealTimeLight::Point(wanted)) => {
                if !point.is_some_and(|p| same_point(p, &wanted)) {
                    commands.entity(entity).insert(wanted);
                }
                if spot_now.is_some() {
                    commands.entity(entity).remove::<SpotLight>();
                }
            }
            Some(RealTimeLight::Spot(wanted)) => {
                if !spot_now.is_some_and(|s| same_spot(s, &wanted)) {
                    commands.entity(entity).insert(wanted);
                }
                if point.is_some() {
                    commands.entity(entity).remove::<PointLight>();
                }
            }
            None => {
                if point.is_some() {
                    commands.entity(entity).remove::<PointLight>();
                }
                if spot_now.is_some() {
                    commands.entity(entity).remove::<SpotLight>();
                }
            }
        }
    }
    for (entity, light, hidden, now) in &spots {
        let intensity = if hidden { 0.0 } else { lumens(light.intensity, light.range) };
        let wanted = spot(light.shining_colour(), intensity, light.range, light.angle, light.shadows && !hidden && quality.casts(), light.fades_evenly, BulbAndOffsets::of_spot(light));
        if !now.is_some_and(|s| same_spot(s, &wanted)) {
            commands.entity(entity).insert(wanted);
        }
    }

    // None once all its light is baked; without its light on lightmaps once that is.
    let baked = sun_baked.map(|baked| *baked).unwrap_or_default();
    let sun = (env.sun_intensity > 0.0 && !baked.probes).then(|| {
        let light = DirectionalLight {
            color: env.sun_color,
            illuminance: sun_lux(env.sun_intensity),
            shadows_enabled: env.sun_shadows && quality.casts(),
            affects_lightmapped_mesh_diffuse: !baked.lightmaps,
            ..default()
        };
        (light, sun_transform(env.sun_direction))
    });
    let cascades = sun_cascades(quality, fog_wall(&env, draw.as_deref(), show.as_deref()));
    let mut have = suns.iter_mut();
    match (have.next(), sun) {
        (Some((_, mut light, mut transform, mut now)), Some((wanted, place))) => {
            if light.color != wanted.color
                || light.illuminance != wanted.illuminance
                || light.shadows_enabled != wanted.shadows_enabled
                || light.affects_lightmapped_mesh_diffuse != wanted.affects_lightmapped_mesh_diffuse
            {
                *light = wanted;
            }
            if now.bounds != cascades.bounds {
                *now = cascades;
            }
            transform.set_if_neq(place);
        }
        (None, Some((wanted, place))) => {
            commands.spawn((Name::new("Sun (per-pixel lighting)"), PerPixelSun, wanted, place, cascades));
        }
        (Some((entity, ..)), None) => commands.entity(entity).despawn(),
        (None, None) => {}
    }
    for (entity, ..) in have {
        commands.entity(entity).despawn();
    }

    if let Some(mut ambient) = ambient {
        if before.0.is_none() {
            before.0 = Some(ambient.clone());
        }
        let brightness = ambient_brightness(env.ambient_intensity);
        if ambient.color != env.ambient_color || ambient.brightness != brightness {
            ambient.color = env.ambient_color;
            ambient.brightness = brightness;
        }
    }
}

/// Per-pixel lighting: a tube light as a row of lights along its length
/// ([`tube_light_parts`]), sharing its light, each following it, shadowed by
/// the tube's [`tube_shadow_light`] when it casts shadows. None for one whose
/// light is all baked ([`InLightmaps`]).
#[allow(clippy::type_complexity)]
fn light_tubes_per_pixel(
    mut commands: Commands,
    project: Option<Res<ProjectSettings>>,
    tubes: Query<(Entity, &NosPointLight, Has<LightHidden>, &GlobalTransform, &InheritedVisibility), Without<InLightmaps>>,
    mut parts: Query<(
        Entity,
        &TubeLightPart,
        Option<&mut PointLight>,
        Option<&mut SpotLight>,
        &mut Transform,
        &mut Visibility,
    )>,
) {
    let quality = shadow_quality(project.as_deref());
    let mut have: std::collections::HashMap<(Entity, usize), Entity> =
        parts.iter().map(|(entity, part, ..)| ((part.light, part.index), entity)).collect();
    for (light_entity, light, hidden, global, visible) in &tubes {
        let count = tube_light_parts(light.length);
        if count < 2 {
            continue;
        }
        let (_, rotation, middle) = global.to_scale_rotation_translation();
        let shown = if visible.get() { Visibility::Inherited } else { Visibility::Hidden };
        // Shadowed by the tube's own shadow light, when it has one.
        let key = casts_shadows(light, hidden, quality).then(|| tube_shadow_key(light_entity));
        for index in 0..count {
            let offset = tube_light_part_offset(light.length, count, index);
            let place = Transform { translation: middle + rotation * Vec3::X * offset, rotation, ..default() };
            let wanted = real_time_light(light, hidden, count, quality, key);
            let Some(part_entity) = have.remove(&(light_entity, index)) else {
                let part = TubeLightPart { light: light_entity, index };
                let mut made = commands.spawn((Name::new("Tube light part (per-pixel lighting)"), part, place, shown));
                match wanted {
                    RealTimeLight::Point(point) => made.insert(point),
                    RealTimeLight::Spot(spot) => made.insert(spot),
                };
                continue;
            };
            let Ok((_, _, point, spot_now, mut transform, mut visibility)) = parts.get_mut(part_entity) else { continue };
            transform.set_if_neq(place);
            visibility.set_if_neq(shown);
            match wanted {
                RealTimeLight::Point(wanted) => match point {
                    Some(point) if same_point(&point, &wanted) => {}
                    Some(mut point) => *point = wanted,
                    None => {
                        commands.entity(part_entity).remove::<SpotLight>().insert(wanted);
                    }
                },
                RealTimeLight::Spot(wanted) => match spot_now {
                    Some(spot_now) if same_spot(&spot_now, &wanted) => {}
                    Some(mut spot_now) => *spot_now = wanted,
                    None => {
                        commands.entity(part_entity).remove::<PointLight>().insert(wanted);
                    }
                },
            }
        }
    }
    // Lights gone, shorter, or no longer tubes.
    for entity in have.into_values() {
        commands.entity(entity).despawn();
    }
}

/// Per-pixel lighting: shadow maps as big, and their edges as smooth, as the
/// project's [`ShadowQuality`] says, for every 3D camera.
fn follow_shadow_quality(
    mut commands: Commands,
    project: Option<Res<ProjectSettings>>,
    point_maps: Option<ResMut<PointLightShadowMap>>,
    spot_maps: Option<ResMut<DirectionalLightShadowMap>>,
    cameras: Query<(Entity, Option<&ShadowFilteringMethod>), With<Camera3d>>,
) {
    let quality = shadow_quality(project.as_deref());
    if let Some(mut maps) = point_maps.filter(|m| m.size != quality.point_map_size()) {
        maps.size = quality.point_map_size();
    }
    if let Some(mut maps) = spot_maps.filter(|m| m.size != quality.spot_map_size()) {
        maps.size = quality.spot_map_size();
    }
    for (camera, filtering) in &cameras {
        if filtering != Some(&quality.filtering()) {
            commands.entity(camera).insert(quality.filtering());
        }
    }
}

/// An object that casts no shadows: neither its meshes nor those of what's
/// attached to it stop any light. Off for the Player's stand-in body (the
/// view and a flashlight are inside it), on for everything else unless the
/// level or game code says otherwise. Per pixel it leaves the meshes out of
/// the shadow maps; per vertex, out of the bake's shadows (still lit, and
/// still giving bounced light). Unreal: `UPrimitiveComponent::CastShadow`.
/// Set by the level (`LevelObjectData::casts_shadow`) and game code
/// (`rendering.set_cast_shadows`).
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct CastsNoShadow;

/// Whether `entity` casts shadows: neither it nor anything it hangs from is
/// [`CastsNoShadow`].
pub fn casts_shadow(entity: Entity, switched_off: &Query<(), With<CastsNoShadow>>, parents: &Query<&ChildOf>) -> bool {
    !switched_off.contains(entity) && !parents.iter_ancestors(entity).any(|up| switched_off.contains(up))
}

/// A mesh given [`NotShadowCaster`] by [`cast_shadows_as_told`], so it's
/// taken away again when it should cast again. One given `NotShadowCaster` by
/// anything else keeps it.
#[derive(Component)]
pub struct ShadowLeftOut;

/// Whether a surface of `material` is see-through, and so casts no shadow:
/// glass, glows, particles, blob shadows, fading things. Cut-outs (masked)
/// aren't: they cast a cut-out shadow (`nos_cutout_shadow.wgsl`).
pub fn see_through(material: &NosMaterial) -> bool {
    !matches!(material.alpha_mode, AlphaMode::Opaque | AlphaMode::Mask(_))
}

/// Per-pixel lighting: meshes cast shadows unless they're see-through (Bevy
/// would draw them solid into the shadow maps) or their object says not
/// ([`CastsNoShadow`]).
#[allow(clippy::type_complexity)]
pub(crate) fn cast_shadows_as_told(
    mut commands: Commands,
    materials: Option<Res<Assets<NosMaterial>>>,
    meshes: Query<(Entity, Option<&MeshMaterial3d<NosMaterial>>, Has<NotShadowCaster>, Has<ShadowLeftOut>), With<Mesh3d>>,
    switched_off: Query<(), With<CastsNoShadow>>,
    parents: Query<&ChildOf>,
) {
    let any_off = !switched_off.is_empty();
    for (entity, material, casts_none, ours) in &meshes {
        let clear = material
            .and_then(|m| materials.as_ref().and_then(|all| all.get(&m.0)))
            .is_some_and(see_through);
        let none = clear || (any_off && !casts_shadow(entity, &switched_off, &parents));
        if none && !casts_none {
            commands.entity(entity).insert((NotShadowCaster, ShadowLeftOut));
        } else if !none && ours {
            commands.entity(entity).remove::<(NotShadowCaster, ShadowLeftOut)>();
        }
    }
}

/// Per-vertex lighting: no real-time lights left, Bevy's ambient light as it
/// was.
#[allow(clippy::type_complexity)]
fn end_per_pixel_lights(
    mut commands: Commands,
    lights: Query<Entity, (Or<(With<PointLight>, With<SpotLight>)>, Or<(With<NosPointLight>, With<NosSpotLight>)>)>,
    made: Query<Entity, Or<(With<PerPixelSun>, With<TubeLightPart>)>>,
    ambient: Option<ResMut<AmbientLight>>,
    mut before: ResMut<AmbientBefore>,
) {
    for entity in &lights {
        commands.entity(entity).remove::<(PointLight, SpotLight)>();
    }
    for entity in &made {
        commands.entity(entity).despawn();
    }
    if let (Some(mut ambient), Some(was)) = (ambient, before.0.take()) {
        *ambient = was;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As one of ours lit per vertex, at every distance, once multiplied into
    /// Bevy's own fade.
    #[test]
    fn a_light_that_fades_evenly_fades_as_lit_per_vertex() {
        let range = 14.0;
        let bevys = |distance: f32| {
            let share = (distance / range).powi(2);
            (1.0 - share * share).powi(2) / distance.powi(2)
        };
        let matched = range / 3.0;
        for curve in [crate::render::FADE_CURVE, crate::render::LEAST_FADE_CURVE, 1.0, 8.0] {
            let lamp = NosPointLight { color: Color::WHITE, intensity: 1.0, range, fade_curve: curve, ..default() };
            let lamp = crate::render::Lamp::new(&lamp, &GlobalTransform::IDENTITY);
            for distance in [0.05, 0.5, 1.0, matched, 9.0, 13.5] {
                let ours = lamp.reaching(Vec3::X * distance).x;
                let through = bevys(distance) * even_fade(range, distance, curve) * matched * matched * (1.0 - 1.0 / 3.0f32).powi(2);
                assert!((through - ours).abs() < ours * 2e-3, "{curve}, {distance}: {through}, {ours}");
            }
        }
        let shader = include_str!("nos_vertex_lit.wgsl");
        assert!(shader.contains("return 81.0 / 4.0 * share / (rest * rest) * curved(1.0 - sqrt(share), curve);"));
        let light = NosPointLight { fades_evenly: true, ..default() };
        let RealTimeLight::Point(even) = real_time_light(&light, false, 1, ShadowQuality::Medium, None) else { panic!() };
        let RealTimeLight::Point(real) = real_time_light(&NosPointLight::default(), false, 1, ShadowQuality::Medium, None) else { panic!() };
        assert!(!same_point(&even, &real), "switched, it's taken over");
    }

    #[test]
    fn warmth_colours_a_light_in_both_lighting_methods() {
        let own = Color::srgb(0.2, 0.6, 1.0);
        let per_pixel = |light: &NosPointLight| match real_time_light(light, false, 1, ShadowQuality::Medium, None) {
            RealTimeLight::Point(point) => point.color,
            RealTimeLight::Spot(spot) => spot.color,
        };
        let per_vertex = |light: &NosPointLight| crate::render::Lamp::new(light, &GlobalTransform::IDENTITY).color;
        for angle in [None, Some(30.0)] {
            let light = NosPointLight { color: own, intensity: 1.0, angle, warmth: 1900.0, ..default() };
            assert_eq!(per_pixel(&light), own, "its own colour until Colour from warmth is on");
            assert_eq!(per_vertex(&light), crate::render::linear_rgb(own));
            let warm = NosPointLight { colour_from_warmth: true, ..light };
            assert_eq!(per_pixel(&warm), warm.shining_colour());
            assert_eq!(per_vertex(&warm), crate::render::linear_rgb(warm.shining_colour()));
            assert!(per_vertex(&warm).x > per_vertex(&light).x && per_vertex(&warm).z < 0.01, "orange: {}", per_vertex(&warm));
        }
    }

    #[test]
    fn the_viewport_wins_then_the_level_then_the_project() {
        use LightingMethod::*;
        assert_eq!(lighting_method_in_use(PerVertex, None, None), PerVertex);
        assert_eq!(lighting_method_in_use(PerPixel, None, None), PerPixel, "the project's");
        assert_eq!(lighting_method_in_use(PerPixel, Some(PerVertex), None), PerVertex, "the level's own");
        assert_eq!(lighting_method_in_use(PerVertex, Some(PerVertex), Some(PerPixel)), PerPixel, "shown to compare");
        assert_eq!(LightingMethod::default(), PerVertex, "the PS2 way by default");

        for method in LightingMethod::ALL {
            assert_eq!(LightingMethod::from_name(method.name()), Some(method));
        }
        assert_eq!(LightingMethod::from_name("per-pixel"), Some(PerPixel));
        assert_eq!(LightingMethod::from_name("PerVertex"), Some(PerVertex));
        assert_eq!(LightingMethod::from_name("lumen"), None);
    }

    /// About what Bevy's physically based lighting gives a white wall facing a
    /// light `distance` away: colour × (1 / π) × candela / distance² × exposure.
    fn bevy_at(lumens: f32, distance: f32) -> f32 {
        lumens / (4.0 * PI) / PI / (distance * distance) * exposure()
    }

    #[test]
    fn a_real_time_light_is_about_as_bright_as_ours() {
        let (intensity, range) = (1.5, 9.0);
        let ours = |distance: f32| intensity * (1.0 - distance / range).powi(2);
        let bevy = lumens(intensity, range);
        assert!((bevy_at(bevy, 3.0) - ours(3.0)).abs() < 1e-3, "the same a third of the way out");
        assert!(bevy_at(bevy, 1.0) > ours(1.0), "brighter near it");
        assert!(bevy_at(bevy, 6.0) < ours(6.0) * 1.2, "not much brighter further out");
        assert!((lumens(3.0, range) - 2.0 * bevy).abs() < 1.0, "twice the intensity, twice the light");

        // The sun: colour × (1 / π) × lux × exposure, facing it.
        assert!((sun_lux(0.8) / PI * exposure() - 0.8).abs() < 1e-4);
        assert!((ambient_brightness(0.3) * AMBIENT_SHARE * exposure() - 0.3).abs() < 1e-4);
        // The shader takes it away again for a material's own light.
        assert!(include_str!("nos_vertex_lit.wgsl").contains(&format!("const AMBIENT_SHARE: f32 = {AMBIENT_SHARE};")));
    }

    /// Bevy's ambient light on a fully rough surface: its `F_AB` and
    /// `EnvBRDFApprox` (`pbr_lighting.wgsl`), which [`AMBIENT_SHARE`] is.
    #[test]
    fn ambient_share_is_what_bevy_gives_back() {
        for n_dot_v in [0.1_f32, 0.5, 1.0] {
            let (c0, c1) = (Vec4::new(-1.0, -0.0275, -0.572, 0.022), Vec4::new(1.0, 0.0425, 1.04, -0.04));
            let r = c0 * 1.0 + c1;
            let a004 = (r.x * r.x).min((-9.28 * n_dot_v).exp2()) * r.x + r.y;
            let (scale, bias) = (-1.04 * a004 + r.z, 1.04 * a004 + r.w);
            let white = scale + bias;
            assert!((white - AMBIENT_SHARE).abs() < 0.005, "{white} at {n_dot_v}");
        }
    }

    #[test]
    fn bounced_light_is_a_share_of_ours_from_all_around() {
        let (intensity, range) = (2.0, 6.0);
        let bevy = lumens(intensity, range);
        for distance in [0.0, 1.0, 2.0, 4.5] {
            let ours = intensity * (1.0 - distance / range).powi(2);
            assert!((bounced_light(bevy, range, distance) - BOUNCED_LIGHT * ours).abs() < 1e-4, "at {distance} m");
        }
        assert_eq!(bounced_light(bevy, range, range + 1.0), 0.0, "none past its range");
        assert!(BOUNCED_LIGHT > 0.0 && BOUNCED_LIGHT < 1.0, "less than the light itself");
    }

    fn app(method: LightingMethod) -> App {
        let mut app = App::new();
        let mut project = ProjectSettings::default();
        project.rendering.lighting_method = method;
        app.add_plugins(MinimalPlugins)
            .insert_resource(project)
            .insert_resource(NosEnvironment { sun_intensity: 0.6, ambient_intensity: 0.2, ..default() })
            .insert_resource(AmbientLight::default())
            .add_plugins(LightingMethodPlugin);
        app
    }

    #[test]
    fn per_pixel_lights_with_real_time_lights_and_per_vertex_without() {
        let mut app = app(LightingMethod::PerPixel);
        let world = app.world_mut();
        let bulb = world.spawn(NosPointLight { intensity: 2.0, range: 6.0, ..default() }).id();
        let tube = world.spawn(NosPointLight { length: 0.2, ..default() }).id();
        let spot_lamp = world.spawn(NosPointLight { angle: Some(30.0), ..default() }).id();
        let off = world.spawn((NosPointLight::default(), LightHidden)).id();
        let torch = world.spawn(NosSpotLight::default()).id();
        app.update();

        let world = app.world();
        assert_eq!(world.resource::<ActiveLightingMethod>().0, LightingMethod::PerPixel);
        let point = world.get::<PointLight>(bulb).expect("a placed light, lit in real time");
        assert_eq!((point.intensity, point.range), (lumens(2.0, 6.0), 6.0));
        assert_eq!(world.get::<PointLight>(tube).unwrap().radius, 0.1, "a short tube: one light, half its length big");
        let spot_light = world.get::<SpotLight>(spot_lamp).expect("a placed spot light");
        assert!((spot_light.outer_angle - 30f32.to_radians()).abs() < 1e-5);
        assert!(world.get::<PointLight>(spot_lamp).is_none());
        assert_eq!(world.get::<PointLight>(off).unwrap().intensity, 0.0, "switched off by game code");
        assert!(world.get::<SpotLight>(torch).is_some(), "the flashlight too");
        let mut suns = app.world_mut().query_filtered::<&DirectionalLight, With<PerPixelSun>>();
        let suns: Vec<f32> = suns.iter(app.world()).map(|s| s.illuminance).collect();
        assert_eq!(suns, [sun_lux(0.6)], "the level's sun");
        assert_eq!(app.world().resource::<AmbientLight>().brightness, ambient_brightness(0.2));

        // A light changed while playing follows; nothing is inserted again
        // when nothing changed.
        app.world_mut().get_mut::<NosPointLight>(bulb).unwrap().intensity = 1.0;
        app.update();
        assert_eq!(app.world().get::<PointLight>(bulb).unwrap().intensity, lumens(1.0, 6.0));
        let tick = app.world().entity(tube).get_ref::<PointLight>().unwrap().last_changed();
        app.update();
        assert_eq!(app.world().entity(tube).get_ref::<PointLight>().unwrap().last_changed(), tick);

        // The level asks for per-vertex: none of them left, the ambient light as
        // it was.
        app.world_mut().resource_mut::<NosEnvironment>().lighting_method = Some(LightingMethod::PerVertex);
        app.update();
        let world = app.world_mut();
        assert_eq!(world.resource::<ActiveLightingMethod>().0, LightingMethod::PerVertex);
        assert_eq!(world.query::<&PointLight>().iter(world).count(), 0);
        assert_eq!(world.query::<&SpotLight>().iter(world).count(), 0);
        assert_eq!(world.query::<&PerPixelSun>().iter(world).count(), 0);
        assert_eq!(world.resource::<AmbientLight>().brightness, AmbientLight::default().brightness);
        assert!(world.get::<NosPointLight>(bulb).is_some(), "our lights stay");
    }

    #[test]
    fn a_tube_light_is_a_row_of_lights_sharing_its_light() {
        assert_eq!(tube_light_parts(0.0), 1, "a bulb");
        assert_eq!(tube_light_parts(0.2), 1, "too short to split");
        assert_eq!(tube_light_parts(1.2), 5);
        assert_eq!(tube_light_parts(2.6), 11, "the length of a bedroom wall's neon");
        assert_eq!(tube_light_parts(20.0), MAX_TUBE_LIGHT_PARTS);
        let offsets: Vec<f32> = (0..3).map(|i| tube_light_part_offset(1.2, 3, i)).collect();
        assert!(offsets.iter().zip([-0.4, 0.0, 0.4]).all(|(a, b)| (a - b).abs() < 1e-6), "{offsets:?}");

        let mut app = app(LightingMethod::PerPixel);
        let turned = Transform::from_xyz(1.0, 2.0, 3.0).with_rotation(Quat::from_rotation_y(PI / 2.0));
        let shown = (GlobalTransform::from(turned), InheritedVisibility::VISIBLE);
        let light = NosPointLight { intensity: 3.0, range: 4.2, length: 2.6, ..default() };
        let tube = app.world_mut().spawn((light, turned, shown)).id();
        app.update();

        let parts = |app: &mut App| {
            let world = app.world_mut();
            let mut parts: Vec<_> = world
                .query::<(&TubeLightPart, &PointLight, &Transform, &Visibility)>()
                .iter(world)
                .map(|(part, point, place, shown)| (*part, point.clone(), *place, *shown))
                .collect();
            parts.sort_by_key(|(part, ..)| part.index);
            parts
        };
        let row = parts(&mut app);
        assert_eq!(app.world().get::<PointLight>(tube).unwrap().intensity, 0.0, "no light at its middle, only its shadows");
        assert_eq!(row.len(), 11);
        assert!(row.iter().all(|(part, ..)| part.light == tube));
        let total: f32 = row.iter().map(|(_, point, ..)| point.intensity).sum();
        assert!((total - lumens(3.0, 4.2)).abs() < 1e-2, "the same light in all, split: {total}");
        assert!(row.iter().all(|(_, point, ..)| point.range == 4.2 && (point.radius - 2.6 / 22.0).abs() < 1e-6));
        // Along the light's own X axis, turned with it: the world's -Z here.
        let ends = (row[0].2.translation, row[10].2.translation);
        let half = tube_light_part_offset(2.6, 11, 10);
        assert!(ends.0.abs_diff_eq(Vec3::new(1.0, 2.0, 3.0 + half), 1e-4), "{ends:?}");
        assert!(ends.1.abs_diff_eq(Vec3::new(1.0, 2.0, 3.0 - half), 1e-4), "{ends:?}");
        assert!(row.iter().all(|(.., shown)| *shown == Visibility::Inherited));

        // Switched off by game code, hidden, then shorter: the row follows.
        app.world_mut().entity_mut(tube).insert(LightHidden);
        app.update();
        assert!(parts(&mut app).iter().all(|(_, point, ..)| point.intensity == 0.0));
        app.world_mut().entity_mut(tube).remove::<LightHidden>().insert(InheritedVisibility::HIDDEN);
        app.update();
        assert!(parts(&mut app).iter().all(|(.., shown)| *shown == Visibility::Hidden));
        app.world_mut().get_mut::<NosPointLight>(tube).unwrap().length = 1.2;
        app.update();
        assert_eq!(parts(&mut app).len(), 5);

        // Nothing changes when nothing did.
        let first = app.world_mut().query_filtered::<Entity, With<TubeLightPart>>().iter(app.world()).next().unwrap();
        let changed = app.world().entity(first).get_ref::<PointLight>().unwrap().last_changed();
        app.update();
        assert_eq!(app.world().entity(first).get_ref::<PointLight>().unwrap().last_changed(), changed);

        // Gone with the light; none per vertex.
        app.world_mut().despawn(tube);
        app.update();
        assert!(parts(&mut app).is_empty());
        let tube = app.world_mut().spawn((NosPointLight { length: 2.6, ..default() }, turned, shown)).id();
        app.update();
        assert_eq!(parts(&mut app).len(), 11);
        app.world_mut().resource_mut::<NosEnvironment>().lighting_method = Some(LightingMethod::PerVertex);
        app.update();
        assert!(parts(&mut app).is_empty() && app.world().get::<PointLight>(tube).is_none());
    }

    #[test]
    fn a_light_whose_light_is_all_baked_has_no_real_time_light_or_shadow_map() {
        let mut app = app(LightingMethod::PerPixel);
        let shown = (GlobalTransform::IDENTITY, InheritedVisibility::VISIBLE);
        let lamp = NosPointLight { mode: super::super::LightMobility::Baked, shadows: true, ..default() };
        let baked = app.world_mut().spawn((lamp.clone(), InLightmaps { version: 1 })).id();
        let spot = app.world_mut().spawn((NosPointLight { angle: Some(40.0), ..lamp.clone() }, InLightmaps { version: 1 })).id();
        let tube = app.world_mut().spawn((NosPointLight { length: 2.6, ..lamp.clone() }, InLightmaps { version: 1 }, shown)).id();
        let unbaked = app.world_mut().spawn(lamp.clone()).id();
        let unbaked_tube = app.world_mut().spawn((NosPointLight { length: 2.6, ..lamp }, shown)).id();
        app.update();
        let world = app.world_mut();
        assert!(world.get::<PointLight>(baked).is_none() && world.get::<SpotLight>(spot).is_none() && world.get::<PointLight>(tube).is_none());
        let parts: Vec<Entity> = world.query::<&TubeLightPart>().iter(world).map(|part| part.light).collect();
        assert_eq!(parts, vec![unbaked_tube; 11], "only the unbaked tube's row");
        // Not baked (no lightmaps, a light added since): lit and shadowed live.
        assert!(world.get::<PointLight>(unbaked).is_some_and(|light| light.shadows_enabled && light.intensity > 0.0));
        assert!(world.get::<PointLight>(unbaked_tube).is_some_and(|light| light.shadows_enabled), "its row's shadow");

        // No longer baked (moved since, or made Dynamic): live again.
        app.world_mut().entity_mut(baked).remove::<InLightmaps>();
        app.world_mut().entity_mut(tube).remove::<InLightmaps>();
        app.update();
        let world = app.world_mut();
        assert!(world.get::<PointLight>(baked).is_some_and(|light| light.shadows_enabled));
        assert_eq!(world.query::<&TubeLightPart>().iter(world).filter(|part| part.light == tube).count(), 11);
        // Baked again: its row goes.
        app.world_mut().entity_mut(tube).insert(InLightmaps { version: 2 });
        app.update();
        let world = app.world_mut();
        assert_eq!(world.query::<&TubeLightPart>().iter(world).filter(|part| part.light == tube).count(), 0);
        assert!(world.get::<PointLight>(tube).is_none());
    }

    #[test]
    fn shadow_quality_sets_the_shadow_maps() {
        use ShadowQuality::*;
        assert_eq!(ShadowQuality::default(), Medium);
        assert_eq!((Medium.point_map_size(), Medium.spot_map_size()), (1024, 2048), "Bevy's own sizes");
        assert_eq!(Medium.filtering(), ShadowFilteringMethod::default(), "and its own soft edges");
        assert!(Low.point_map_size() < Medium.point_map_size() && Medium.point_map_size() < High.point_map_size());
        assert_eq!(Low.filtering(), ShadowFilteringMethod::Hardware2x2, "hard edges");
        assert_eq!((Low.spot_map_size(), High.spot_map_size()), (1024, 2048), "the sun shares it: no 4096 px cascades");
        assert!(!Off.casts() && ShadowQuality::ALL[1..].iter().all(|q| q.casts()));
        let names: Vec<&str> = ShadowQuality::ALL.iter().map(|q| q.name()).collect();
        assert_eq!(names, ["Off", "Low", "Medium", "High"]);
    }

    #[test]
    fn a_spot_tubes_middle_has_its_parts_cone() {
        // The shader treats a place outside the middle spot's cone as
        // unshadowed (its map doesn't reach there): the cone must be the parts'.
        let mut app = app(LightingMethod::PerPixel);
        app.insert_resource(PointLightShadowMap::default()).insert_resource(DirectionalLightShadowMap::default());
        let down = Transform::from_rotation(Quat::from_rotation_x(-PI / 2.0));
        let tube = NosPointLight { length: 2.0, angle: Some(40.0), ..default() };
        let tube = app.world_mut().spawn((tube, down, GlobalTransform::from(down), InheritedVisibility::VISIBLE)).id();
        app.update();
        let world = app.world_mut();
        let key = tube_shadow_key(tube);
        let middle = world.get::<SpotLight>(tube).unwrap().clone();
        assert!(middle.shadows_enabled && middle.intensity == 0.0 && middle.radius == key);
        let parts: Vec<(SpotLight, Transform)> =
            world.query_filtered::<(&SpotLight, &Transform), With<TubeLightPart>>().iter(world).map(|(s, t)| (s.clone(), *t)).collect();
        assert!(!parts.is_empty());
        for (part, place) in parts {
            assert_eq!((part.outer_angle, part.inner_angle), (middle.outer_angle, middle.inner_angle));
            assert!(!part.shadows_enabled && part.shadow_depth_bias == -key);
            assert!(place.rotation.abs_diff_eq(down.rotation, 1e-5), "shining the same way");
        }
    }

    #[test]
    fn lights_cast_shadows_per_pixel_when_theirs_are_on() {
        let mut app = app(LightingMethod::PerPixel);
        app.insert_resource(PointLightShadowMap::default()).insert_resource(DirectionalLightShadowMap::default());
        let world = app.world_mut();
        let bulb = world.spawn(NosPointLight::default()).id();
        let fill = world.spawn(NosPointLight { shadows: false, ..default() }).id();
        let spot_lamp = world.spawn(NosPointLight { angle: Some(30.0), ..default() }).id();
        let torch = world.spawn(NosSpotLight::default()).id();
        let tube = world.spawn((NosPointLight { length: 2.6, ..default() }, GlobalTransform::IDENTITY, InheritedVisibility::VISIBLE)).id();
        let off = world.spawn((NosPointLight::default(), LightHidden)).id();
        let torch_off = world.spawn((NosSpotLight::default(), LightHidden)).id();
        let camera = world.spawn(Camera3d::default()).id();
        app.update();

        let casts = |app: &mut App| {
            let world = app.world_mut();
            let point = |e: Entity| world.get::<PointLight>(e).unwrap().shadows_enabled;
            let spot = |e: Entity| world.get::<SpotLight>(e).unwrap().shadows_enabled;
            [point(bulb), point(fill), spot(spot_lamp), spot(torch)]
        };
        assert_eq!(casts(&mut app), [true, false, true, true], "on by default, as Unreal's; off where a light says");
        let world = app.world();
        let bias = |e: Entity| world.get::<PointLight>(e).map(|l| (l.shadow_depth_bias, l.shadow_normal_bias)).unwrap();
        let ours = (SHADOW_OFFSET, SHADOW_OFFSET_ON_SLOPES);
        assert_eq!((bias(bulb), bias(tube)), (ours, ours), "a tube's shadow light too");
        assert!(!world.get::<PointLight>(off).unwrap().shadows_enabled, "switched off: no shadow maps drawn");
        assert!(!world.get::<SpotLight>(torch_off).unwrap().shadows_enabled, "a flashlight switched off neither");
        let world = app.world_mut();
        let parts: Vec<(bool, f32)> =
            world.query_filtered::<&PointLight, With<TubeLightPart>>().iter(world).map(|p| (p.shadows_enabled, p.shadow_depth_bias)).collect();
        assert_eq!(parts.len(), 11);
        // The whole row shadowed from its middle: one shadow map for the tube,
        // found by the parts' key.
        let key = tube_shadow_key(tube);
        assert!(key >= 1.0);
        assert!(parts.iter().all(|&(on, bias)| !on && bias == -key), "no part casts its own: {parts:?}");
        let middle = world.get::<PointLight>(tube).unwrap();
        assert!(middle.shadows_enabled && middle.intensity == 0.0 && middle.radius == key);
        assert_eq!(middle.range, 8.0 + 1.3, "as far as its ends reach");
        assert_eq!(world.resource::<PointLightShadowMap>().size, 1024);
        assert_eq!(world.get::<ShadowFilteringMethod>(camera), Some(&ShadowFilteringMethod::Gaussian));

        // A tube whose Shadows are off: no shadow light, parts unmarked.
        app.world_mut().get_mut::<NosPointLight>(tube).unwrap().shadows = false;
        app.update();
        let world = app.world_mut();
        assert!(world.get::<PointLight>(tube).is_none());
        let biases: Vec<f32> = world.query_filtered::<&PointLight, With<TubeLightPart>>().iter(world).map(|p| p.shadow_depth_bias).collect();
        assert!(biases.iter().all(|&b| b == SHADOW_OFFSET), "{biases:?}");
        app.world_mut().get_mut::<NosPointLight>(tube).unwrap().shadows = true;
        app.update();
        assert!(app.world().get::<PointLight>(tube).is_some_and(|p| p.shadows_enabled));

        // Its own offsets, a tube's on its shadow light, and a bulb's size (a tube's
        // on its parts). One below 0 would be a tube's key.
        let world = app.world_mut();
        let set = |light: &mut NosPointLight, offset: f32| {
            (light.shadow_offset, light.shadow_offset_on_slopes, light.bulb_size) = (offset, 3.0, 0.4);
        };
        set(&mut world.get_mut::<NosPointLight>(bulb).unwrap(), -2.0);
        set(&mut world.get_mut::<NosPointLight>(tube).unwrap(), 0.1);
        set(&mut world.get_mut::<NosPointLight>(spot_lamp).unwrap(), f32::NAN);
        {
            let mut torch = world.get_mut::<NosSpotLight>(torch).unwrap();
            (torch.shadow_offset, torch.shadow_offset_on_slopes, torch.bulb_size) = (0.1, 3.0, 0.4);
        }
        app.update();
        let world = app.world_mut();
        let point = |e: Entity| world.get::<PointLight>(e).map(|l| (l.shadow_depth_bias, l.shadow_normal_bias, l.radius)).unwrap();
        assert_eq!((point(bulb), point(tube)), ((0.0, 3.0, 0.2), (0.1, 3.0, key)));
        let spot = |e: Entity| world.get::<SpotLight>(e).map(|l| (l.shadow_depth_bias, l.shadow_normal_bias, l.radius)).unwrap();
        assert_eq!((spot(spot_lamp), spot(torch)), ((SPOT_SHADOW_OFFSET, 3.0, 0.2), (0.1, 3.0, 0.2)));
        let parts = world.query_filtered::<&PointLight, With<TubeLightPart>>().iter(world).map(|p| p.radius).collect::<Vec<_>>();
        assert!(parts.iter().all(|&radius| radius == 0.2), "as thick as its bulb: {parts:?}");
        // Only one of them changed is seen too.
        app.world_mut().get_mut::<NosPointLight>(bulb).unwrap().shadow_offset_on_slopes = 4.0;
        app.update();
        assert_eq!(app.world().get::<PointLight>(bulb).unwrap().shadow_normal_bias, 4.0);

        // Switched by game code, then the project's quality changes.
        app.world_mut().get_mut::<NosSpotLight>(torch).unwrap().shadows = false;
        app.update();
        assert_eq!(casts(&mut app), [true, false, true, false]);
        app.world_mut().resource_mut::<ProjectSettings>().rendering.shadow_quality = ShadowQuality::High;
        app.update();
        let world = app.world();
        assert_eq!(world.resource::<PointLightShadowMap>().size, 2048);
        assert_eq!(world.resource::<DirectionalLightShadowMap>().size, 2048, "spot lights' and the sun's maps");
        app.world_mut().resource_mut::<ProjectSettings>().rendering.shadow_quality = ShadowQuality::Low;
        app.update();
        assert_eq!(app.world().get::<ShadowFilteringMethod>(camera), Some(&ShadowFilteringMethod::Hardware2x2));
        app.world_mut().resource_mut::<ProjectSettings>().rendering.shadow_quality = ShadowQuality::Off;
        app.update();
        assert_eq!(casts(&mut app), [false; 4], "none at all");
    }

    #[test]
    fn the_suns_shadows_reach_as_far_as_the_quality_and_the_fog_say() {
        use ShadowQuality::*;
        for quality in [Low, Medium, High] {
            for fog in [None, Some(500.0), Some(22.0), Some(0.0), Some(-3.0), Some(f32::NAN)] {
                let cascades = sun_cascades(quality, fog);
                assert_eq!(cascades.bounds.len(), quality.sun_cascades());
                assert!(cascades.bounds[0] > cascades.minimum_distance && cascades.bounds.is_sorted(), "{:?}", cascades.bounds);
            }
        }
        let reach = |quality, fog| *sun_cascades(quality, fog).bounds.last().unwrap();
        assert!((reach(Medium, None) - 80.0).abs() < 1e-3);
        assert!((reach(Medium, Some(22.0)) - 22.0).abs() < 1e-3, "none drawn where the fog hides everything");
        assert!((reach(Medium, Some(500.0)) - 80.0).abs() < 1e-3, "nor past the quality's");
        assert!((reach(High, Some(1.0)) - LEAST_SUN_DISTANCE).abs() < 1e-3);
        assert!(reach(Low, None) < reach(Medium, None) && reach(Medium, None) < reach(High, None));
        let bounds = sun_cascades(Medium, None).bounds;
        assert!((bounds[1] / bounds[0] - SUN_CASCADE_STEP).abs() < 1e-3);
    }

    #[test]
    fn the_sun_casts_shadows_per_pixel_unless_the_level_says_not() {
        let mut app = app(LightingMethod::PerPixel);
        app.world_mut().resource_mut::<NosEnvironment>().fog_enabled = false;
        app.update();
        let sun = |app: &mut App| {
            let world = app.world_mut();
            let (light, cascades) = world.query_filtered::<(&DirectionalLight, &CascadeShadowConfig), With<PerPixelSun>>().single(world).unwrap();
            (light.shadows_enabled, cascades.bounds.len(), cascades.bounds.last().unwrap().round())
        };
        assert_eq!(sun(&mut app), (true, 3, 80.0), "on by default, as Unreal's sun");

        // Fog comes in, and the editor's viewport hides it again.
        let mut env = app.world_mut().resource_mut::<NosEnvironment>();
        (env.fog_enabled, env.fog_end) = (true, 30.0);
        app.update();
        assert_eq!(sun(&mut app), (true, 3, 30.0));
        app.insert_resource(ShowFlags { fog: false, ..default() });
        app.update();
        assert_eq!(sun(&mut app), (true, 3, 80.0));

        // The same sun, left alone when nothing changed.
        let made = app.world_mut().query_filtered::<Entity, With<PerPixelSun>>().single(app.world()).unwrap();
        let ticks = |app: &App| {
            let sun = app.world().entity(made);
            (sun.get_ref::<DirectionalLight>().unwrap().last_changed(), sun.get_ref::<CascadeShadowConfig>().unwrap().last_changed())
        };
        let before = ticks(&app);
        app.update();
        assert_eq!(ticks(&app), before);

        app.world_mut().resource_mut::<ProjectSettings>().rendering.shadow_quality = ShadowQuality::High;
        app.update();
        assert_eq!(sun(&mut app), (true, 4, 150.0));
        app.world_mut().resource_mut::<NosEnvironment>().sun_shadows = false;
        app.update();
        assert!(!sun(&mut app).0, "the level's switch");
        app.world_mut().resource_mut::<NosEnvironment>().sun_shadows = true;
        app.world_mut().resource_mut::<ProjectSettings>().rendering.shadow_quality = ShadowQuality::Off;
        app.update();
        assert!(!sun(&mut app).0, "no real-time shadows at all");
    }

    /// A sun whose light the lightmaps hold gives what has a lightmap none of
    /// its diffuse light (changed since or not: never twice), and one baked into
    /// the probes as it is now no real-time light at all.
    #[test]
    fn a_baked_sun_leaves_the_lightmaps_alone_and_a_kept_one_is_gone() {
        let mut app = app(LightingMethod::PerPixel);
        app.update();
        let mut sun = |baked: SunInLightmaps| {
            app.insert_resource(baked);
            app.update();
            let world = app.world_mut();
            world.query_filtered::<&DirectionalLight, With<PerPixelSun>>().single(world).ok().map(|light| light.affects_lightmapped_mesh_diffuse)
        };
        assert_eq!(sun(SunInLightmaps::default()), Some(true), "nothing baked: live everywhere");
        assert_eq!(sun(SunInLightmaps { lightmaps: true, probes: false, version: 1 }), Some(false), "Both, or a Baked one changed since");
        assert_eq!(sun(SunInLightmaps { lightmaps: true, probes: true, version: 1 }), None, "Baked as it is: all baked");
        assert_eq!(sun(SunInLightmaps::default()), Some(true));
    }

    #[test]
    fn the_sun_follows_the_time_of_day_and_is_gone_when_it_gives_no_light() {
        use crate::render::{sky::Sky, time_of_day::{day_at, DayNow}};
        let mut app = app(LightingMethod::PerPixel);
        app.update();
        let mut sun = |hours: f32| {
            let level = app.world().resource::<NosEnvironment>().clone();
            app.insert_resource(DayNow(Some(day_at(hours, &Sky::day(), &level))));
            app.update();
            let world = app.world_mut();
            let found = world.query_filtered::<(&DirectionalLight, &Transform), With<PerPixelSun>>().single(world).ok();
            (found.map(|(light, place)| (light.illuminance, light.shadows_enabled, *place.forward())), world.resource::<AmbientLight>().brightness)
        };
        let (noon, day_ambient) = sun(12.0);
        let (lux, shadows, along) = noon.unwrap();
        assert!((lux - sun_lux(0.6)).abs() < 1.0 && shadows);
        assert!(along.distance(-Sky::day().disc_dir()) < 1e-3, "from the sky's sun, not Level Settings' direction");
        let (evening, _) = sun(16.0);
        assert!(evening.unwrap().2.distance(along) > 0.5, "it moved");
        assert_eq!(sun(18.25).0, None, "below the horizon: no light, so no shadow maps");
        let (moon, night_ambient) = sun(0.0);
        assert!(moon.unwrap().0 < lux * 0.2 && night_ambient < day_ambient * 0.5);
    }

    #[test]
    fn surfaces_cast_shadows_unless_see_through_or_told_not_to() {
        let mut app = app(LightingMethod::PerPixel);
        let mut materials = Assets::<NosMaterial>::default();
        let solid = materials.add(NosMaterial::default());
        let glass = materials.add(NosMaterial { alpha_mode: AlphaMode::Blend, ..default() });
        let leaves = materials.add(NosMaterial { alpha_mode: AlphaMode::Mask(0.5), ..default() });
        app.insert_resource(materials);
        let world = app.world_mut();
        let mesh = |material: &Handle<NosMaterial>| (Mesh3d::default(), MeshMaterial3d(material.clone()));
        let wall = world.spawn(mesh(&solid)).id();
        let window = world.spawn(mesh(&glass)).id();
        let plant = world.spawn(mesh(&leaves)).id();
        let kept = world.spawn((mesh(&solid), NotShadowCaster)).id();
        // A model whose object casts none: its meshes, however deep.
        let body = world.spawn(CastsNoShadow).id();
        let arm = world.spawn((mesh(&solid), ChildOf(body))).id();
        let hand = world.spawn((mesh(&solid), ChildOf(arm))).id();
        app.update();
        let casts_none = |app: &App, e: Entity| app.world().get::<NotShadowCaster>(e).is_some();
        assert!(!casts_none(&app, wall));
        assert!(casts_none(&app, window), "glass casts none");
        assert!(!casts_none(&app, plant), "a cut-out casts a cut-out shadow");
        assert!(casts_none(&app, kept), "one told so elsewhere keeps it");
        assert!(casts_none(&app, arm) && casts_none(&app, hand), "its object says not");

        // Glass made solid (a fade ends) casts again, as does the body switched
        // back on; the other stays as told.
        app.world_mut().resource_mut::<Assets<NosMaterial>>().get_mut(&glass).unwrap().alpha_mode = AlphaMode::Opaque;
        app.world_mut().entity_mut(body).remove::<CastsNoShadow>();
        app.update();
        assert!(!casts_none(&app, window));
        assert!(!casts_none(&app, arm) && !casts_none(&app, hand));
        assert!(casts_none(&app, kept));
    }

    #[test]
    fn per_vertex_makes_no_real_time_lights() {
        let mut app = app(LightingMethod::PerVertex);
        app.world_mut().spawn(NosPointLight::default());
        app.world_mut().spawn(NosSpotLight::default());
        app.update();
        app.update();
        let world = app.world_mut();
        assert_eq!(world.query::<&PointLight>().iter(world).count(), 0);
        assert_eq!(world.query::<&SpotLight>().iter(world).count(), 0);
        assert_eq!(world.query::<&DirectionalLight>().iter(world).count(), 0);
        assert_eq!(world.resource::<AmbientLight>().brightness, AmbientLight::default().brightness, "untouched");

        // Shown per pixel for a moment (the editor's viewport), then not.
        world.resource_mut::<LightingMethodOverride>().0 = Some(LightingMethod::PerPixel);
        app.update();
        assert_eq!(app.world().resource::<ActiveLightingMethod>().0, LightingMethod::PerPixel);
        assert_eq!(app.world_mut().query::<&PointLight>().iter(app.world()).count(), 1);
        app.world_mut().resource_mut::<LightingMethodOverride>().0 = None;
        app.update();
        assert_eq!(app.world_mut().query::<&PointLight>().iter(app.world()).count(), 0);
    }
}
