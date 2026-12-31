//! PS2-style rendering.
//!
//! * [`NosMaterial`] – Gouraud (per-vertex) lighting, baked vertex colour
//!   lighting, per-vertex fog, 16-bit colour quantisation and ordered dither;
//!   or, with the Lighting Method set to per-pixel ([`lighting`]), real-time
//!   lights at each pixel with the same textures, fog and colour levels, then
//!   bloom and tone mapping ([`picture`]), with corners darkened
//!   ([`ambient_occlusion`]) and light showing in foggy air ([`volumetric_fog`]).
//! * [`NosRenderTarget`] – the scene renders into an image the size of where it's
//!   shown (the window, or the editor's viewport) times a render scale (Unreal:
//!   screen percentage; 1 by default, less for the PS2's big pixels), stretched
//!   with nearest filtering into the screen picture ([`NosRenderTarget::screen`],
//!   always at the screen's own size), where screen widgets are drawn on top,
//!   sharp; that's shown in the editor's viewport or full screen via
//!   [`NosPresentPlugin`].
//! * glTF imports from Blender automatically have their `StandardMaterial`
//!   swapped for a [`NosMaterial`].
//! * A surface can have other textures blended over its own where they're painted
//!   in Blender ([`texture_layers`]), and sway in the level's wind ([`wind`]).
//! * A surface can have a light of its own instead of the level's lights and fog
//!   ([`OwnLight`]): a model shown in a widget.

pub mod ambient_occlusion;
pub mod draw_mode;
pub mod leaves;
pub mod lighting;
mod level_light;
pub(crate) mod mipmap;
pub mod picture;
pub mod post_process_volume;
pub mod screen_effect;
pub mod sky;
pub mod texture_facts;
pub mod texture_layers;
pub mod time_of_day;
pub mod volumetric_fog;
pub mod light_groups;
mod light_settings;
mod warmth;
pub mod wind;
pub mod world_light;

pub use light_groups::LightGroups;
pub(crate) use light_groups::OnLightmap;
pub use light_settings::{
    FADE_CURVE, LEAST_FADE_CURVE, MOST_BOUNCE, MOST_BULB_SIZE, MOST_FADE_CURVE, MOST_SHADOW_OFFSET, MOST_SHADOW_OFFSET_ON_SLOPES, MOST_SHINE, SHADOW_OFFSET,
    SHADOW_OFFSET_ON_SLOPES, SPOT_SHADOW_OFFSET, SPOT_SHADOW_OFFSET_ON_SLOPES,
};
pub(crate) use light_settings::{clamp_bounce, clamp_bulb_size, clamp_fade_curve, clamp_shadow_offset, clamp_shadow_offset_on_slopes, clamp_shine};
pub use warmth::{LEAST_WARMTH, MOST_WARMTH, WHITE_WARMTH};
pub(crate) use warmth::clamp_warmth;

use std::collections::HashMap;

use crate::{project::{ProjectRendering, ProjectSettings}, settings::UserSettings};

use bevy::{
    asset::{embedded_asset, load_internal_asset, weak_handle, RenderAssetUsages},
    core_pipeline::tonemapping::Tonemapping,
    math::Affine3A,
    image::ImageSampler,
    prelude::*,
    pbr::{MaterialPipeline, MaterialPipelineKey, MeshPipelineKey},
    render::{
        camera::RenderTarget,
        mesh::MeshVertexBufferLayoutRef,
        view::RenderLayers,
        render_resource::{
            AsBindGroup, Extent3d, FragmentState, PrimitiveState, RenderPipelineDescriptor, ShaderRef, SpecializedMeshPipelineError,
            TextureDimension, TextureFormat, TextureUsages,
        },
        storage::ShaderStorageBuffer,
    },
    transform::TransformSystem,
    ui::IsDefaultUiCamera,
};

/// Max number of dynamic point lights evaluated per vertex.
pub const MAX_DYNAMIC_LIGHTS: usize = 8;

const SHADER_PATH: &str = "embedded://nos_engine/render/nos_vertex_lit.wgsl";
/// Cut-outs' shadows: a fragment shader for Bevy's shadow maps, and the vertex
/// shader there of what sways.
const CUTOUT_SHADOW_SHADER: Handle<Shader> = weak_handle!("e8146b3a-07d9-45c2-a6f1-3d92c5b80e67");

/// [`NosMaterial::particles`] of a surface that draws no particles worked out on the
/// graphics card: one that's never out, as the shader reads none there.
pub const NO_PARTICLES: Handle<ShaderStorageBuffer> = weak_handle!("2c7e94b1-6f03-4d8a-a5b2-93e01f6c7d48");

/// The bytes of one particle worked out on the graphics card (`NosGpuParticle` in
/// `nos_vertex_lit.wgsl`).
pub(crate) const GPU_PARTICLE_BYTES: usize = 80;

const FLAG_UNLIT: u32 = 1;
const FLAG_VCOL_IS_LIGHTING: u32 = 2;
const FLAG_ALPHA_MASK: u32 = 4;
const FLAG_ADD: u32 = 8;
const FLAG_SEE_THROUGH: u32 = 16;
/// Bits 8 to 11: the [`DrawMode`](draw_mode::DrawMode)'s index.
const DRAW_MODE_SHIFT: u32 = 8;

pub struct NosRenderPlugin;

impl Plugin for NosRenderPlugin {
    fn build(&self, app: &mut App) {
        embedded_asset!(app, "nos_vertex_lit.wgsl");
        load_internal_asset!(app, CUTOUT_SHADOW_SHADER, "nos_cutout_shadow.wgsl", Shader::from_wgsl);
        let project = app.world().get_resource::<ProjectSettings>();
        let switches = project.map_or_else(default, |p| NosRenderSettings::from_project(&p.rendering));
        if let Some(mut buffers) = app.world_mut().get_resource_mut::<Assets<ShaderStorageBuffer>>() {
            buffers.insert(&NO_PARTICLES, ShaderStorageBuffer::new(&[0; GPU_PARTICLE_BYTES], default()));
        }

        app.add_plugins((sky::SkyPlugin, time_of_day::TimeOfDayPlugin, world_light::WorldLightPlugin, screen_effect::ScreenEffectPlugin, post_process_volume::PostProcessVolumePlugin, picture::PicturePlugin, ambient_occlusion::AmbientOcclusionPlugin, volumetric_fog::VolumetricFogPlugin, wind::WindPlugin, level_light::LevelLightPlugin, draw_mode::DrawModePlugin, lighting::LightingMethodPlugin, light_settings::LightSettingsPlugin, light_groups::LightGroupsPlugin)).add_plugins(crate::widget::model::ModelPicturePlugin).add_plugins(crate::widget::material::WidgetMaterialPlugin).add_plugins(MaterialPlugin::<NosMaterial> {
            // Lit per vertex, shadows are baked into vertex colours or drawn as
            // blobs, and there are no Bevy lights, so no shadow maps are drawn;
            // per pixel, the real-time lights whose Shadows are on draw our
            // surfaces into their shadow maps (`lighting`), cut-outs with their
            // holes (`nos_cutout_shadow.wgsl`). Prepasses are drawn only for
            // cameras with ambient occlusion (`ambient_occlusion`).
            prepass_enabled: true,
            shadows_enabled: true,
            ..default()
        })
        .init_resource::<NosEnvironment>()
        .init_resource::<mipmap::PreparedTextures>()
        .init_resource::<texture_facts::TextureFiles>()
        .insert_resource(switches)
        .register_type::<NosPointLight>()
        .register_type::<NosSpotLight>()
        .add_systems(PreStartup, create_render_target)
        .add_systems(Startup, spawn_screen_camera)
        .add_systems(
            Update,
            (
                follow_project_rendering.run_if(resource_exists_and_changed::<ProjectSettings>),
                convert_gltf_materials,
                mipmap::prepare_textures,
                texture_layers::build_layers,
                leaves::keep_full,
                sync_clear_color,
                resize_render_target.run_if(resource_changed::<NosRenderTarget>),
            )
                .chain(),
        )
        .add_systems(
            PostUpdate,
            (leaves::hold_crowns, sync_material_uniforms, make_graph_shaders).chain().after(TransformSystem::TransformPropagate),
        );
    }
}

// ---------------------------------------------------------------------------
// Settings / environment
// ---------------------------------------------------------------------------

/// The most a surface's `glow_brightness` can be.
pub const MOST_GLOW_BRIGHTNESS: f32 = 50.0;

/// How materials and textures are set up: the project's (Project Settings >
/// Rendering, [`ProjectRendering`]), followed when they change; textures and
/// models loaded from then on get them. The render scale isn't here: it's the
/// player's, in [`crate::settings::UserSettings`] (game code: `settings.set_render_scale`).
#[derive(Resource, Clone, Debug, PartialEq)]
pub struct NosRenderSettings {
    /// Replace `StandardMaterial`s spawned from glTF scenes with `NosMaterial`.
    pub convert_gltf_materials: bool,
    /// Show texture pixels as blocks up close instead of blurring them.
    pub force_nearest_textures: bool,
    /// Use smaller copies of textures in the distance. Without them, detail
    /// finer than the screen's pixels sparkles.
    pub mipmaps: bool,
}

impl Default for NosRenderSettings {
    fn default() -> Self {
        Self {
            convert_gltf_materials: true,
            force_nearest_textures: true,
            mipmaps: true,
        }
    }
}

impl NosRenderSettings {
    /// The project's switches (Unreal reads its renderer settings from
    /// `DefaultEngine.ini` as it starts).
    pub fn from_project(rendering: &ProjectRendering) -> Self {
        Self {
            convert_gltf_materials: rendering.convert_gltf_materials,
            force_nearest_textures: rendering.force_nearest_textures,
            mipmaps: rendering.mipmaps,
        }
    }
}

/// Project Settings > Rendering changed (in the editor): what's loaded next
/// follows it.
fn follow_project_rendering(project: Res<ProjectSettings>, mut settings: ResMut<NosRenderSettings>) {
    settings.set_if_neq(NosRenderSettings::from_project(&project.rendering));
}

/// The level's light, fog and colour depth: its sun, ambient light and fog as its
/// Directional Light, Ambient Light and Height Fog objects give them
/// ([`world_light`], written here each frame; not saved), the rest as Level
/// Settings has them and the level saves them (Unreal: World Settings). What
/// draws with it reads [`time_of_day::EnvironmentNow`]: it as it is at the sky's
/// time of day.
#[derive(Resource, Clone, Debug, PartialEq)]
pub struct NosEnvironment {
    pub ambient_color: Color,
    pub ambient_intensity: f32,
    /// Direction the sunlight travels (pointing away from the sun).
    pub sun_direction: Vec3,
    pub sun_color: Color,
    pub sun_intensity: f32,
    /// Whether things cast shadows in the sun's light (on by default, as
    /// Unreal's Cast Shadows on a Directional Light): in real time per pixel,
    /// baked per vertex.
    pub sun_shadows: bool,
    /// How much the sun's (or moon's) light shows in volumetric fog, as
    /// [`NosPointLight::fog_glow`].
    pub sun_fog_glow: f32,
    /// Its Directional Light's Mobility ([`world_light::NosDirectionalLight::mobility`]):
    /// lit per pixel, Baked or Both bake it into the lightmaps. Dynamic where a
    /// Sky's time of day moves it ([`time_of_day::EnvironmentNow`]). Lit per vertex
    /// it's baked into static objects whatever this says.
    pub sun_mobility: LightMobility,
    pub fog_enabled: bool,
    pub fog_color: Color,
    pub fog_start: f32,
    pub fog_end: f32,
    /// Where the fog thins out from: its Height Fog's height.
    pub fog_height: f32,
    /// How fast it thins out above `fog_height`, a metre (and thickens below);
    /// 0 for as thick at every height ([`world_light::NosHeightFog::thinning`]).
    pub fog_thinning: f32,
    /// How much of what's far it hides at most, 0 to 1
    /// ([`world_light::NosHeightFog::strength`]).
    pub fog_strength: f32,
    /// `fog_color` is the Sky's horizon, at its time of day too
    /// ([`world_light::NosHeightFog::colour_from_sky`]).
    pub fog_colour_from_sky: bool,
    /// Levels per colour channel the level is drawn in: 31 = RGB555 (16-bit),
    /// 0 = disabled. The engine's own unless an Effect Volume set to Everywhere
    /// says otherwise ([`post_process_volume::level_colour_levels`]).
    pub color_levels: f32,
    /// 4x4 ordered dither over the colour levels, as `color_levels`.
    pub dither: bool,
    /// This level's Lighting Method (Level Settings), over the project's;
    /// `None` follows the project's. See [`lighting`].
    pub lighting_method: Option<lighting::LightingMethod>,
    /// What sways in it: objects and copies with a [`wind::Sway`].
    pub wind: wind::Wind,
}

impl Default for NosEnvironment {
    fn default() -> Self {
        Self {
            ambient_color: Color::srgb(0.45, 0.48, 0.6),
            ambient_intensity: 0.35,
            sun_direction: Vec3::new(-0.4, -1.0, -0.3),
            sun_color: Color::srgb(1.0, 0.9, 0.75),
            sun_intensity: 0.9,
            sun_shadows: true,
            sun_fog_glow: 1.0,
            sun_mobility: LightMobility::Dynamic,
            fog_enabled: true,
            fog_color: Color::srgb(0.32, 0.36, 0.45),
            fog_start: 12.0,
            fog_end: 55.0,
            fog_height: 0.0,
            fog_thinning: 0.0,
            fog_strength: 1.0,
            fog_colour_from_sky: false,
            color_levels: 31.0,
            dither: true,
            lighting_method: None,
            wind: wind::Wind::default(),
        }
    }
}

/// Whether the level's fog is drawn: it's on, and neither the view mode nor the
/// viewport's switches leave it out.
pub(crate) fn fog_shown(env: &NosEnvironment, draw: Option<&draw_mode::DrawMode>, show: Option<&draw_mode::ShowFlags>) -> bool {
    env.fog_enabled && env.fog_strength > 0.0 && draw.is_none_or(|d| d.shows_fog()) && show.is_none_or(|s| s.fog)
}

/// How far the eye sees when the fog drawn hides everything beyond its end, the
/// same way at every height and fully: nothing further needs drawing into
/// shadows or volumetric fog. `None` when something further can show.
pub(crate) fn fog_wall(env: &NosEnvironment, draw: Option<&draw_mode::DrawMode>, show: Option<&draw_mode::ShowFlags>) -> Option<f32> {
    let hides_all = env.fog_strength >= 1.0 && env.fog_thinning <= 0.0;
    (hides_all && fog_shown(env, draw, show)).then_some(env.fog_end)
}

/// Is a light used at runtime, by the baker, or both
/// (roughly Unreal's Movable / Static / Stationary).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Reflect, serde::Serialize, serde::Deserialize)]
pub enum LightMobility {
    /// Only evaluated at runtime (per vertex). Moves, flickers, etc.
    #[default]
    Dynamic,
    /// Only baked: into vertex colours of [`crate::bake::StaticGeometry`], and
    /// lit per pixel into the level's lightmaps and light probes
    /// ([`crate::lightmap`]), after which it has no real-time light at all
    /// (until then, it's lit in real time per pixel).
    Baked,
    /// Baked AND evaluated at runtime (lights static geometry twice;
    /// use for lights that must also light characters).
    Both,
}

impl LightMobility {
    /// Its number, C++'s: 0 Dynamic, 1 Baked, 2 Both.
    pub fn index(self) -> u32 {
        match self {
            Self::Dynamic => 0,
            Self::Baked => 1,
            Self::Both => 2,
        }
    }
}

/// A light placed in the level: a bulb, a tube (`length`) or a spot (`angle`).
/// Baked into static geometry, or evaluated per vertex by [`NosMaterial`].
#[derive(Component, Clone, Debug, PartialEq, Reflect)]
#[require(Transform, Visibility)]
pub struct NosPointLight {
    pub color: Color,
    pub intensity: f32,
    pub range: f32,
    pub mode: LightMobility,
    /// Metres along the object's X axis, for light bars and neon tubes.
    pub length: f32,
    /// A spot light shines along the object's forward direction (-Z). Degrees
    /// from the middle of the cone to its edge; `None` shines all around.
    pub angle: Option<f32>,
    /// Whether things cast shadows in it (Properties' Shadows, on by
    /// default). Per vertex, baked into the walls: dynamic lights never cast
    /// any. Per pixel, in real time whatever its mobility, except a tube's, and
    /// a Baked light's once baked into the lightmaps (baked there).
    pub shadows: bool,
    /// How much its light shows in volumetric fog (per pixel), as a share of
    /// what it'd be: 0 for none. Not a Baked light's once baked into the
    /// lightmaps: the fog takes its light from their light probes. Unreal:
    /// Volumetric Scattering Intensity.
    pub fog_glow: f32,
    /// Lit per pixel: its light fades evenly to its range, as lit per vertex
    /// ([`Lamp::reaching`]), instead of as a real lamp's (with the square of the
    /// distance), which is very bright close by: for one that shines on things
    /// right in front of it. Unreal: Use Inverse Squared Falloff, turned off.
    pub fades_evenly: bool,
    /// How fast it dies off towards its range where it fades evenly (lit per
    /// vertex always, per pixel with `fades_evenly`): its light times what's left
    /// of the way, 0 to 1, to this power. [`FADE_CURVE`] until set, lower reaches
    /// further, higher is gone sooner ([`LEAST_FADE_CURVE`] to
    /// [`MOST_FADE_CURVE`]). Unreal: Light Falloff Exponent.
    pub fade_curve: f32,
    /// Lit per pixel, how strong its shiny spots are: 0 none, 1 as a real
    /// light's, at most [`MOST_SHINE`]. Unreal: Specular Scale.
    pub shine: f32,
    /// How much of its light comes back from what it lights: 0 none, 1 as a real
    /// light's, at most [`MOST_BOUNCE`]. In the bake, and lit per pixel in the
    /// light a point light gets back from the room ([`lighting::BOUNCED_LIGHT`];
    /// a spot light gets none). Unreal: Indirect Lighting Intensity.
    pub bounce: f32,
    /// Lit per pixel, how big what shines is: metres across, 0 for a point, at
    /// most [`MOST_BULB_SIZE`]. The bigger, the softer its shadows' edges, the
    /// more so the further from what casts them (not with Shadow Quality Low,
    /// [`lighting::ShadowQuality`]), and the wider its shiny spots. A tube is as
    /// thick. Unreal: Source Radius, which is half of it.
    pub bulb_size: f32,
    /// Lit per pixel, how far towards the light its shadows are looked up, in
    /// metres, so that surfaces don't shadow themselves: more against speckles,
    /// less where shadows don't touch what casts them. [`SHADOW_OFFSET`] until
    /// set (a level's Spot Light [`SPOT_SHADOW_OFFSET`]), at most
    /// [`MOST_SHADOW_OFFSET`]. Unreal: Shadow Bias.
    pub shadow_offset: f32,
    /// As `shadow_offset`, but off the surface the way it faces, in pixels of the
    /// shadow map: against stripes where light only grazes it.
    /// [`SHADOW_OFFSET_ON_SLOPES`] until set (a level's Spot Light
    /// [`SPOT_SHADOW_OFFSET_ON_SLOPES`]), at most
    /// [`MOST_SHADOW_OFFSET_ON_SLOPES`]. Unreal: Shadow Slope Bias.
    pub shadow_offset_on_slopes: f32,
    /// Whether its shadows cut its light in volumetric fog (per pixel, with
    /// `shadows`); off, it shines through things there, which takes less time.
    /// Unreal: Cast Volumetric Shadow.
    pub shadows_in_fog: bool,
    /// Its Warmth in kelvin ([`LEAST_WARMTH`] to [`MOST_WARMTH`], white at
    /// [`WHITE_WARMTH`]): the colour it shines with `colour_from_warmth`.
    /// Unreal: Temperature.
    pub warmth: f32,
    /// Shines its `color` times its Warmth's colour (both lighting methods).
    /// Unreal: Use Temperature.
    pub colour_from_warmth: bool,
    /// The Light groups it's in: it lights only objects that share one with it
    /// ([`light_groups`] says what that means for shadows, fog and bounced
    /// light), in both lighting methods. Group 1 until set. Unreal: Lighting
    /// Channels.
    pub groups: LightGroups,
}

impl NosPointLight {
    /// The colour it shines: its `color`, times its Warmth's colour when
    /// `colour_from_warmth` is on (else `color` itself).
    pub fn shining_colour(&self) -> Color {
        warmth::shining_colour(self.color, self.warmth, self.colour_from_warmth)
    }
}

/// The most a light's `fog_glow` can be.
pub const MOST_FOG_GLOW: f32 = 100.0;

/// The longest a tube light can be, in metres (its `length`: Properties' Tube
/// length, `light.set_tube_length`).
pub const MOST_TUBE_LENGTH: f32 = 50.0;

/// A light's `fog_glow` kept in range; something that isn't a number is 0, as
/// below 0 is.
pub(crate) fn clamp_fog_glow(share: f32) -> f32 {
    share.max(0.0).min(MOST_FOG_GLOW)
}

/// [`NosPointLight`] ready for calculations.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Lamp {
    pub position: Vec3,
    /// From the middle to one end.
    pub axis: Vec3,
    pub forward: Vec3,
    /// Linear, times intensity.
    pub color: Vec3,
    pub range: f32,
    /// Cosine of the cone's edge; below -1 for no cone.
    pub edge: f32,
    pub shadows: bool,
    /// [`NosPointLight::fade_curve`].
    pub curve: f32,
    /// [`NosPointLight::bounce`], for the bake.
    pub bounce: f32,
    /// [`NosPointLight::groups`]: whoever works out its light asks them first.
    pub groups: LightGroups,
}

impl Lamp {
    pub fn new(light: &NosPointLight, transform: &GlobalTransform) -> Self {
        let (_, rotation, position) = transform.to_scale_rotation_translation();
        Self {
            position,
            axis: rotation * Vec3::X * light.length / 2.0,
            forward: rotation * Vec3::NEG_Z,
            color: linear_rgb(light.shining_colour()) * light.intensity,
            range: light.range,
            edge: light.angle.map_or(-2.0, |angle| angle.to_radians().cos()),
            shadows: light.shadows,
            curve: clamp_fade_curve(light.fade_curve),
            bounce: clamp_bounce(light.bounce),
            groups: light.groups,
        }
    }

    /// A spot light game code added, as the shaders light with it.
    pub fn of_spot(spot: &NosSpotLight, transform: &GlobalTransform) -> Self {
        let (_, rotation, position) = transform.to_scale_rotation_translation();
        Self {
            position,
            axis: Vec3::ZERO,
            forward: rotation * Vec3::NEG_Z,
            color: linear_rgb(spot.shining_colour()) * spot.intensity,
            range: spot.range,
            edge: spot.angle.to_radians().cos(),
            shadows: spot.shadows,
            curve: clamp_fade_curve(spot.fade_curve),
            bounce: 0.0,
            groups: spot.groups,
        }
    }

    /// Light that reaches a point `offset` away from the lamp, if nothing is in
    /// the way. Same as in `nos_vertex_lit.wgsl`.
    pub fn reaching(&self, offset: Vec3) -> Vec3 {
        let distance = offset.length();
        let fade = (1.0 - distance / self.range).max(0.0);
        let mut cone = 1.0;
        if self.edge >= -1.0 {
            let along = offset.dot(self.forward) / distance.max(1e-4);
            let inside = ((along - self.edge) / (1.0 - self.edge).max(1e-4)).clamp(0.0, 1.0);
            let t = (inside / 0.7).min(1.0);
            cone = t * t * (3.0 - 2.0 * t);
        }
        light_settings::faded(self.color, fade, self.curve) * cone
    }
}

impl Default for NosPointLight {
    fn default() -> Self {
        Self {
            color: Color::srgb(1.0, 0.8, 0.5),
            intensity: 1.5,
            range: 8.0,
            mode: LightMobility::Dynamic,
            length: 0.0,
            angle: None,
            shadows: true,
            fog_glow: 1.0,
            fades_evenly: false,
            fade_curve: FADE_CURVE,
            shine: 1.0,
            bounce: 1.0,
            bulb_size: 0.0,
            shadow_offset: SHADOW_OFFSET,
            shadow_offset_on_slopes: SHADOW_OFFSET_ON_SLOPES,
            shadows_in_fog: true,
            warmth: WHITE_WARMTH,
            colour_from_warmth: false,
            groups: default(),
        }
    }
}

/// A spot light drawn per pixel, so its edge stays round on big triangles: a
/// cone of light along the object's forward direction (-Z), such as a game's
/// flashlight. Game code adds it with `light.add_spot_light`; lamps placed in a
/// level are [`NosPointLight`]s (a Spot Light object is one with an angle). Only
/// one is drawn at a time, the first shown. Lit per vertex, like the dynamic
/// point lights it shines through walls; per pixel it casts shadows.
#[derive(Component, Clone, Debug, Reflect)]
#[require(Transform, Visibility)]
pub struct NosSpotLight {
    pub color: Color,
    pub intensity: f32,
    pub range: f32,
    /// Degrees from the middle of the cone to its edge.
    pub angle: f32,
    /// Whether things cast shadows in it, in real time when lit per pixel
    /// (none per vertex). On unless game code says otherwise
    /// (`light.set_cast_shadows`).
    pub shadows: bool,
    /// As [`NosPointLight::fog_glow`] (`light.set_fog_glow`).
    pub fog_glow: f32,
    /// As [`NosPointLight::fades_evenly`] (`light.set_fades_evenly`).
    pub fades_evenly: bool,
    /// As [`NosPointLight::fade_curve`] (`light.set_fade_curve`).
    pub fade_curve: f32,
    /// As [`NosPointLight::shine`] (`light.set_shine`).
    pub shine: f32,
    /// As [`NosPointLight::bulb_size`] (`light.set_bulb_size`).
    pub bulb_size: f32,
    /// As [`NosPointLight::shadow_offset`], [`SPOT_SHADOW_OFFSET`] until set
    /// (`light.set_shadow_offset`).
    pub shadow_offset: f32,
    /// As [`NosPointLight::shadow_offset_on_slopes`],
    /// [`SPOT_SHADOW_OFFSET_ON_SLOPES`] until set
    /// (`light.set_shadow_offset_on_slopes`).
    pub shadow_offset_on_slopes: f32,
    /// As [`NosPointLight::shadows_in_fog`] (`light.set_shadows_in_fog`).
    pub shadows_in_fog: bool,
    /// As [`NosPointLight::warmth`] (`light.set_warmth`).
    pub warmth: f32,
    /// As [`NosPointLight::colour_from_warmth`] (`light.set_colour_from_warmth`).
    pub colour_from_warmth: bool,
    /// As [`NosPointLight::groups`] (`light.set_groups`).
    pub groups: LightGroups,
}

impl NosSpotLight {
    /// As [`NosPointLight::shining_colour`].
    pub fn shining_colour(&self) -> Color {
        warmth::shining_colour(self.color, self.warmth, self.colour_from_warmth)
    }
}

impl Default for NosSpotLight {
    fn default() -> Self {
        Self {
            color: Color::srgb(1.0, 0.95, 0.82),
            intensity: 1.8,
            range: 14.0,
            angle: 24.0,
            shadows: true,
            fog_glow: 1.0,
            fades_evenly: false,
            fade_curve: FADE_CURVE,
            shine: 1.0,
            bulb_size: 0.0,
            shadow_offset: SPOT_SHADOW_OFFSET,
            shadow_offset_on_slopes: SPOT_SHADOW_OFFSET_ON_SLOPES,
            shadows_in_fog: true,
            warmth: WHITE_WARMTH,
            colour_from_warmth: false,
            groups: default(),
        }
    }
}

/// A light switched off by game code (`light.set_visible`): it gives no light
/// until shown again or play stops. Baked light stays in the walls.
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct LightHidden;

pub fn linear_rgb(c: Color) -> Vec3 {
    let l = c.to_linear();
    Vec3::new(l.red, l.green, l.blue)
}

fn linear_vec4(c: Color) -> Vec4 {
    let l = c.to_linear();
    Vec4::new(l.red, l.green, l.blue, l.alpha)
}

// ---------------------------------------------------------------------------
// Material
// ---------------------------------------------------------------------------

pub use level_light::LevelLight;
pub use uniform::{NosGraphValues, NosLevelLight, NosMaterialUniform};

mod uniform {
    // The ShaderType derive generates per-field `check` helpers that newer
    // rustc flags as dead code.
    #![allow(dead_code)]
    use super::{texture_layers::LAYERS, MAX_DYNAMIC_LIGHTS};
    use bevy::{math::Vec4, render::render_resource::ShaderType};

    /// GPU side layout; must match `NosMaterial` in `nos_vertex_lit.wgsl`.
    #[derive(Clone, Copy, Debug, Default, PartialEq, ShaderType)]
    pub struct NosMaterialUniform {
        pub base_color: Vec4,
        /// Per-pixel lighting's surface: roughness, metalness, and the share of
        /// each light that comes back from the room ([`super::lighting::BOUNCED_LIGHT`]);
        /// and, having nothing to do with it, the lightmaps' usual texels a metre
        /// (the Lightmap Texels view mode's).
        pub surface: Vec4,
        /// A light of its own ([`super::OwnLight`]): from all around, towards it, and
        /// its colour; all 0 for none (the level's light is [`NosLevelLight`]).
        pub own_ambient: Vec4,
        pub own_sun_dir: Vec4,
        pub own_sun_color: Vec4,
        /// Texture repeats, and how far it moves per second.
        pub tiling: Vec4,
        pub flags: u32,
        pub color_levels: f32,
        pub dither: f32,
        /// Each texture layer's repeats, and 1 if it has a texture
        /// ([`super::texture_layers`]).
        pub layer_tiling: [Vec4; LAYERS],
        /// How it sways and where it's held ([`super::wind`]).
        pub sway: Vec4,
        pub sway_held: Vec4,
        /// From the world to its object's crown, where that's a ball of radius 1:
        /// the columns of its matrix, then its translation ([`super::leaves`]).
        pub crown: [Vec4; 4],
    }

    /// What a material built from blocks gives its shader as it's drawn
    /// ([`crate::material::graph::Compiled::values`]); must match `NosGraphValues` in
    /// `nos_vertex_lit.wgsl`.
    #[derive(Clone, Copy, Debug, Default, PartialEq, ShaderType)]
    pub struct NosGraphValues {
        pub values: [Vec4; crate::material::graph::MOST_VALUES],
    }

    /// The level's light as every surface sees it this frame, in one buffer all
    /// materials share ([`super::level_light`]); must match `NosLevelLight` in
    /// `nos_vertex_lit.wgsl`.
    #[derive(Clone, Copy, Debug, Default, PartialEq, ShaderType)]
    pub struct NosLevelLight {
        pub ambient: Vec4,
        /// Towards the sun; and, having nothing to do with it, the Light groups the
        /// spot light is in, where there's room.
        pub sun_dir: Vec4,
        pub sun_color: Vec4,
        /// Its alpha: the height it thins out from.
        pub fog_color: Vec4,
        /// Start, end, how much it hides at most (0 for none), how fast it thins out higher up.
        pub fog_params: Vec4,
        /// The dynamic lights lit per vertex (none per pixel): position, range.
        pub point_pos: [Vec4; MAX_DYNAMIC_LIGHTS],
        /// Colour times intensity, and the Light groups it's in
        /// ([`super::light_groups`]).
        pub point_color: [Vec4; MAX_DYNAMIC_LIGHTS],
        pub point_axis: [Vec4; MAX_DYNAMIC_LIGHTS],
        pub point_dir: [Vec4; MAX_DYNAMIC_LIGHTS],
        /// Position, range.
        pub spot_pos: Vec4,
        /// Direction it shines, cosine of the cone's edge.
        pub spot_dir: Vec4,
        /// Black when there is none.
        pub spot_color: Vec4,
        pub light_count: u32,
    }
}

// Its bindings start at 100, as a Bevy material extension's: per-pixel
// lighting imports Bevy's lighting functions, which bring the standard
// material's own bindings (0 to 30) with them.
#[derive(Asset, TypePath, AsBindGroup, Clone, Debug)]
#[bind_group_data(NosMaterialKey)]
pub struct NosMaterial {
    /// Filled in automatically every frame from the material fields below,
    /// [`NosEnvironment`] and the active [`NosPointLight`]s.
    #[uniform(100)]
    pub uniform: NosMaterialUniform,
    #[texture(101)]
    #[sampler(102)]
    pub texture: Option<Handle<Image>>,
    pub base_color: Color,
    /// Ignore all lighting (screens, skyboxes, emissive signs).
    pub unlit: bool,
    /// How bright an `unlit` surface is when lit per pixel, times its colour:
    /// above 1 it's brighter than the screen shows, so it glows (bloom). Lit per
    /// vertex nothing is brighter than its colour. Unreal: a brightness
    /// multiplied into a material's Emissive Color.
    pub glow_brightness: f32,
    /// Treat vertex colours as baked lighting (replaces ambient + sun) rather
    /// than as a tint. Meshes without vertex colours are lit by ambient + sun.
    pub vertex_color_is_lighting: bool,
    pub alpha_mode: AlphaMode,
    /// How often the texture repeats, times the mesh's own coordinates.
    pub tiling: Vec2,
    /// The texture moves this far per second.
    pub scroll: Vec2,
    /// How rough the surface is when lit per pixel, 0 (a mirror's sharp
    /// highlights) to 1 (none): a model's own from Blender, else 1 (matte, as
    /// glTF's and Godot's default), so a shape with only a texture (a wall, a
    /// floor) doesn't shine like plastic. Per-vertex lighting has no highlights.
    pub roughness: f32,
    /// How much like metal it is when lit per pixel, 0 to 1: a model's own.
    pub metallic: f32,
    /// Which way the surface faces at each texel, in the tangent space of the
    /// mesh (glTF's `normalTexture`, Blender's Normal Map node): bumps and
    /// grooves that catch the light. Read only when lit per pixel, on meshes
    /// with tangents (made when a model has none, [`convert_gltf_materials`]).
    /// Built from blocks (`graph`): their second texture instead, read in either
    /// lighting method (a material file has no maps; the textures a material may
    /// bind are few, 16 on a weak graphics card, all taken).
    #[texture(103)]
    #[sampler(104)]
    pub normal_map: Option<Handle<Image>>,
    /// Roughness in green and metalness in blue at each texel, times
    /// `roughness` and `metallic` (glTF's `metallicRoughnessTexture`: Blender
    /// puts the images plugged into Roughness and Metallic together into it).
    /// Read only when lit per pixel. Built from blocks: their third texture instead.
    #[texture(105)]
    #[sampler(106)]
    pub metallic_roughness_map: Option<Handle<Image>>,
    /// Lit per pixel: set every frame by the engine from the Lighting Method in
    /// use ([`lighting::ActiveLightingMethod`]), not by hand.
    pub per_pixel: bool,
    /// Textures blended over `texture` where they're painted; `None` for a
    /// surface of one texture. Its own maps above count where its own texture
    /// shows; what's painted has its `roughness` and no bumps.
    pub layers: Option<texture_layers::SurfaceLayers>,
    /// Filled in automatically from `layers`: their textures as one picture.
    #[texture(107, dimension = "2d_array")]
    #[sampler(108)]
    pub layer_textures: Option<Handle<Image>>,
    /// Filled in automatically from `layers`: their mask.
    #[texture(109)]
    #[sampler(110)]
    pub layer_mask: Option<Handle<Image>>,
    /// How it sways in the wind; `None` if it doesn't.
    pub sway: Option<wind::SurfaceSway>,
    /// Whether it's thin, as leaves are: both sides of its faces drawn, normals that
    /// aren't its own.
    pub leaves: leaves::SurfaceLeaves,
    /// A cut-out that stays as full far away as close by: the texture it has in its
    /// file, of which `texture` becomes a copy with other smaller copies
    /// ([`leaves::keep_full`]).
    pub full_texture_of: Option<Handle<Image>>,
    /// Filled in automatically ([`leaves::hold_crowns`]) where `leaves.crown` is set:
    /// from the world to its object's crown.
    pub crown: Affine3A,
    /// Lit by this light alone, whichever the lighting method: nothing of the
    /// level's lights, fog, sky or view mode. Its vertex colours tint it.
    pub own_light: Option<OwnLight>,
    /// The level's wind, the same for every material: leave it as it is.
    #[storage(111, read_only, visibility(vertex))]
    pub wind: Handle<ShaderStorageBuffer>,
    /// The level's lightmaps, the same for every material, set by the engine
    /// ([`crate::lightmap`]): leave it as it is.
    #[texture(112, dimension = "2d_array")]
    #[sampler(113)]
    pub lightmaps: Option<Handle<Image>>,
    /// The level's light this frame, the same for every material ([`LevelLight`]):
    /// leave it as it is.
    #[storage(115, read_only, visibility(vertex, fragment))]
    pub level_light: Handle<ShaderStorageBuffer>,
    /// The particles it draws, worked out on the graphics card
    /// ([`crate::particles::gpu`]): its mesh's quads are put where they are, sized and
    /// coloured as they are now; [`NO_PARTICLES`] for every other surface. Set by the
    /// engine: leave it as it is.
    #[storage(116, read_only, visibility(vertex))]
    pub particles: Handle<ShaderStorageBuffer>,
    /// Built from blocks ([`crate::material::graph`]): the function they make, which its
    /// shader calls for its colour, glow and alpha in place of `texture` times
    /// `base_color`; `None` for a plain material. Unreal: a material's compiled graph.
    pub graph: Option<GraphShader>,
    /// What its blocks give their function as it's drawn. Their textures are `texture`,
    /// `normal_map` and `metallic_roughness_map`, read with `texture`'s sampler.
    #[uniform(114)]
    pub graph_values: NosGraphValues,
    /// The player's Material Quality, which its blocks' By Quality blocks choose by: set
    /// every frame by the engine from their settings ([`crate::settings::UserSettings`]) for
    /// a material that has some, not by hand.
    pub quality: crate::material::MaterialQuality,
}

/// A material's blocks as a shader ([`NosMaterial::graph`]).
#[derive(Clone, Debug, PartialEq)]
pub struct GraphShader {
    /// Which shader: the same for the same code, never 0.
    pub key: u64,
    /// The WGSL function [`crate::material::graph::SURFACE_FUNCTION`].
    pub code: std::sync::Arc<str>,
    /// It has By Quality blocks: it's compiled for the player's Material Quality
    /// ([`NosMaterial::quality`]).
    pub by_quality: bool,
}

/// Where the engine's shader has the function a material's blocks write in its place.
const GRAPH_CODE: (&str, &str) = ("// GRAPH CODE START", "// GRAPH CODE END");

/// The shader a material of blocks is drawn with: the engine's own with their function
/// (`code`) in it.
pub fn graph_shader_source(code: &str) -> String {
    let shader = include_str!("nos_vertex_lit.wgsl");
    let (Some(start), Some(end)) = (shader.find(GRAPH_CODE.0), shader.find(GRAPH_CODE.1)) else { return shader.to_owned() };
    format!("{}{}\n{code}{}", &shader[..start], GRAPH_CODE.0, &shader[end..])
}

/// The shader a cut-out of blocks leaves its holes out with in shadows and in the depth
/// ambient occlusion reads: the engine's cut-out one with what their function reads
/// (the main shader's GRAPH INPUTS) and their function (`code`) in it.
pub fn graph_prepass_source(code: &str) -> String {
    const INPUTS: (&str, &str) = ("// GRAPH INPUTS START", "// GRAPH INPUTS END");
    let (main, shader) = (include_str!("nos_vertex_lit.wgsl"), include_str!("nos_cutout_shadow.wgsl"));
    let inputs = match (main.find(INPUTS.0), main.find(INPUTS.1)) {
        (Some(start), Some(end)) => &main[start..end],
        _ => "",
    };
    let (Some(start), Some(end)) = (shader.find(GRAPH_CODE.0), shader.find(GRAPH_CODE.1)) else { return shader.to_owned() };
    format!("{}{}\n{inputs}\n{code}{}", &shader[..start], GRAPH_CODE.0, &shader[end..])
}

/// The handle of the shader for blocks of `key` ([`GraphShader::key`]).
pub fn graph_shader(key: u64) -> Handle<Shader> {
    // (Ours alone: random, then the key.)
    Handle::Weak(AssetId::Uuid { uuid: bevy::asset::uuid::Uuid::from_u64_pair(0x6e6f_735f_6772_6170, key) })
}

/// The handle of the cut-out shader for blocks of `key` ([`graph_prepass_source`]).
pub fn graph_prepass_shader(key: u64) -> Handle<Shader> {
    Handle::Weak(AssetId::Uuid { uuid: bevy::asset::uuid::Uuid::from_u64_pair(0x6e6f_735f_6375_7473, key) })
}

/// Makes the shader of each material built from blocks as it comes, once for its blocks.
fn make_graph_shaders(mut events: EventReader<AssetEvent<NosMaterial>>, materials: Res<Assets<NosMaterial>>, shaders: Option<ResMut<Assets<Shader>>>) {
    let Some(mut shaders) = shaders else { return events.clear() };
    for event in events.read() {
        let (AssetEvent::Added { id } | AssetEvent::Modified { id }) = event else { continue };
        let Some(graph) = materials.get(*id).and_then(|material| material.graph.as_ref()) else { continue };
        let handle = graph_shader(graph.key);
        if !shaders.contains(&handle) {
            let shader = Shader::from_wgsl(graph_shader_source(&graph.code), format!("nos_engine/material_blocks_{:016x}.wgsl", graph.key));
            shaders.insert(handle.id(), shader);
            let shader = Shader::from_wgsl(graph_prepass_source(&graph.code), format!("nos_engine/material_blocks_cut_out_{:016x}.wgsl", graph.key));
            shaders.insert(graph_prepass_shader(graph.key).id(), shader);
        }
    }
}

/// A light of a material's own ([`NosMaterial::own_light`]): one from far away, as
/// the sun's, and some from all around.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct OwnLight {
    /// The way it shines, in the world.
    pub direction: Vec3,
    /// Linear, times its strength.
    pub colour: Vec3,
    /// From all around: linear, times its strength.
    pub ambient: Vec3,
    /// Lit this way whatever the picture is lit with: a tool's preview that compares the
    /// two. `None`: as the Lighting Method in use.
    pub method: Option<lighting::LightingMethod>,
}

/// What makes one [`NosMaterial`]'s shader differ from another's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct NosMaterialKey {
    per_pixel: bool,
    normal_map: bool,
    layers: texture_layers::LayerWeights,
    sway: wind::SwayWeights,
    leaves: leaves::SurfaceLeaves,
    own_light: bool,
    /// Its blocks' shader ([`GraphShader::key`]); 0 for none.
    graph: u64,
    /// The Material Quality its blocks are compiled for; High for blocks without By Quality.
    quality: crate::material::MaterialQuality,
    /// It draws particles worked out on the graphics card ([`NosMaterial::particles`]).
    particles: bool,
}

impl From<&NosMaterial> for NosMaterialKey {
    fn from(material: &NosMaterial) -> Self {
        Self {
            per_pixel: material.per_pixel,
            normal_map: material.normal_map.is_some() && material.graph.is_none(),
            layers: texture_layers::LayerWeights::of(material),
            sway: wind::SwayWeights::of(material),
            leaves: material.leaves,
            own_light: material.own_light.is_some(),
            graph: material.graph.as_ref().map_or(0, |graph| graph.key),
            quality: if material.graph.as_ref().is_some_and(|graph| graph.by_quality) { material.quality } else { default() },
            particles: material.particles.id() != NO_PARTICLES.id(),
        }
    }
}

impl Default for NosMaterial {
    fn default() -> Self {
        Self {
            uniform: NosMaterialUniform::default(),
            texture: None,
            base_color: Color::WHITE,
            unlit: false,
            glow_brightness: 1.0,
            vertex_color_is_lighting: true,
            alpha_mode: AlphaMode::Opaque,
            tiling: Vec2::ONE,
            scroll: Vec2::ZERO,
            // Matte, as glTF's own default (a model's comes from Blender).
            roughness: 1.0,
            metallic: 0.0,
            normal_map: None,
            metallic_roughness_map: None,
            per_pixel: false,
            layers: None,
            layer_textures: None,
            layer_mask: None,
            sway: None,
            leaves: default(),
            full_texture_of: None,
            crown: Affine3A::IDENTITY,
            own_light: None,
            wind: wind::WIND_BUFFER,
            lightmaps: None,
            level_light: level_light::LEVEL_LIGHT_BUFFER,
            particles: NO_PARTICLES,
            graph: None,
            graph_values: NosGraphValues::default(),
            quality: default(),
        }
    }
}

impl Material for NosMaterial {
    fn vertex_shader() -> ShaderRef {
        SHADER_PATH.into()
    }

    fn fragment_shader() -> ShaderRef {
        SHADER_PATH.into()
    }

    fn alpha_mode(&self) -> AlphaMode {
        self.alpha_mode
    }

    /// Drawn into shadow maps (per pixel), a cut-out leaves its holes out, so
    /// light passes through them. Bevy runs it only for surfaces that may leave
    /// holes; solid ones are drawn without it. Also for what ambient occlusion
    /// looks at: then every solid surface runs it, for its normals.
    fn prepass_fragment_shader() -> ShaderRef {
        CUTOUT_SHADOW_SHADER.into()
    }

    /// Per-pixel lighting is its own shader (`PER_PIXEL`): only the Lighting
    /// Method in use is compiled and run. A normal map is read only then
    /// (`NOS_NORMAL_MAP`). A camera that keeps light brighter than the screen
    /// ([`picture`]) has the colour levels done after tone mapping instead
    /// (`HIGH_RANGE`); cameras of both kinds can show the same material. Texture
    /// layers are read only by the shader of surfaces that have some
    /// (`NOS_LAYERS`), and the wind only by that of what sways (`NOS_SWAY`), also
    /// where Bevy draws its depth: there with our vertex shader instead of its own.
    /// The backs of faces are drawn where that's asked for ([`leaves`]). A material of
    /// blocks is drawn with their shader ([`graph_shader`], `NOS_GRAPH`); where it may
    /// leave holes, its depth and shadows with their cut-out one ([`graph_prepass_shader`]).
    fn specialize(
        _pipeline: &MaterialPipeline<Self>,
        descriptor: &mut RenderPipelineDescriptor,
        layout: &MeshVertexBufferLayoutRef,
        key: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        let high_range = key.mesh_key.contains(MeshPipelineKey::HDR);
        let NosMaterialKey { layers, sway, leaves, graph, quality, .. } = key.bind_group_data;
        let wanted = layers == texture_layers::LayerWeights::Painted || sway == wind::SwayWeights::Painted;
        let painted = wanted && texture_layers::read_painted(descriptor, layout)?;
        // Nothing painted: it stays still.
        let sway = if sway == wind::SwayWeights::Painted && !painted { wind::SwayWeights::None } else { sway };
        let is_depth = descriptor.vertex.shader_defs.contains(&"PREPASS_PIPELINE".into());
        if is_depth && sway != wind::SwayWeights::None {
            descriptor.vertex.shader = CUTOUT_SHADOW_SHADER;
        }
        let given: &[&str] = match (painted, graph != 0 && !is_depth) {
            (true, true) => &["NOS_PAINTED", "NOS_GRAPH"],
            (true, false) => &["NOS_PAINTED"],
            (false, true) => &["NOS_GRAPH"],
            (false, false) => &[],
        };
        if let Some(fragment) = descriptor.fragment.as_mut().filter(|_| graph != 0 && !is_depth) {
            fragment.shader = graph_shader(graph);
        }
        // Its depth, where it may leave holes: their Cut-out (the vertex stage stays as it is).
        let holes = |fragment: &&mut FragmentState| fragment.shader_defs.contains(&"MAY_DISCARD".into());
        if let Some(fragment) = descriptor.fragment.as_mut().filter(holes).filter(|_| graph != 0 && is_depth) {
            fragment.shader = graph_prepass_shader(graph);
            fragment.shader_defs.push("NOS_GRAPH".into());
        }
        let defs = shader_defs(key.bind_group_data, high_range);
        let quality = quality_def(graph, quality);
        for def in defs.iter().chain(layers.defs(painted)).chain(sway.defs()).chain(leaves.defs()).chain(given).chain(quality.as_ref()).copied() {
            descriptor.vertex.shader_defs.push(def.into());
            if let Some(fragment) = descriptor.fragment.as_mut() {
                fragment.shader_defs.push(def.into());
            }
        }
        leave_out_backs(&mut descriptor.primitive, key.mesh_key, leaves);
        Ok(())
    }
}

/// Leaves out the backs of faces, but of [`leaves`] with both sides. Also in what
/// ambient occlusion looks at ([`ambient_occlusion`], the only one that wants
/// normals), as surfaces themselves are drawn. Bevy doesn't there by itself: a back
/// would be in the view's depth and then not drawn, a hole in the picture. Shadow
/// maps keep them: a one-sided wall casts a shadow from both sides.
fn leave_out_backs(primitive: &mut PrimitiveState, key: MeshPipelineKey, leaves: leaves::SurfaceLeaves) {
    if key.contains(MeshPipelineKey::NORMAL_PREPASS) || leaves.both_sides {
        primitive.cull_mode = leaves.left_out();
    }
}

/// The Material Quality's switch its blocks' shader is compiled with (`graph` its
/// [`GraphShader::key`], 0 for none): only blocks have one, and High none.
fn quality_def(graph: u64, quality: crate::material::MaterialQuality) -> Option<&'static str> {
    quality.shader_def().filter(|_| graph != 0)
}

/// The shader's switches for a material: per-vertex materials get none but for a
/// light of their own, so their shader is the PS2 one whatever maps they have.
fn shader_defs(key: NosMaterialKey, high_range: bool) -> Vec<&'static str> {
    let per_pixel = key.per_pixel;
    let switches = [
        ("PER_PIXEL", per_pixel),
        ("NOS_NORMAL_MAP", per_pixel && key.normal_map),
        (picture::HIGH_RANGE, per_pixel && high_range),
        ("NOS_OWN_LIGHT", key.own_light),
        ("NOS_GPU_PARTICLES", key.particles),
    ];
    switches.into_iter().filter(|(_, on)| *on).map(|(def, _)| def).collect()
}

/// Lighting shared by every material this frame.
#[derive(Clone, Copy, Default)]
struct FrameLighting {
    ambient: Vec4,
    sun_dir: Vec4,
    sun_color: Vec4,
    fog_color: Vec4,
    fog_params: Vec4,
    point_pos: [Vec4; MAX_DYNAMIC_LIGHTS],
    point_color: [Vec4; MAX_DYNAMIC_LIGHTS],
    point_axis: [Vec4; MAX_DYNAMIC_LIGHTS],
    point_dir: [Vec4; MAX_DYNAMIC_LIGHTS],
    spot_pos: Vec4,
    spot_dir: Vec4,
    spot_color: Vec4,
    light_count: u32,
    color_levels: f32,
    dither: f32,
    /// The draw mode, in its place among the flags.
    draw_flags: u32,
    /// Light brighter than the screen counts: lit per pixel, in a view mode that
    /// shows it.
    bright_light: bool,
    /// The lightmaps' texels a metre unless an object has its own, for the
    /// Lightmap Texels view mode ([`crate::bake::BakeSettings::lightmap_texels_per_metre`]).
    lightmap_texels: f32,
}

impl FrameLighting {
    /// What every material reads of it from the buffer they share.
    fn level_light(&self) -> NosLevelLight {
        NosLevelLight {
            ambient: self.ambient,
            sun_dir: self.sun_dir,
            sun_color: self.sun_color,
            fog_color: self.fog_color,
            fog_params: self.fog_params,
            point_pos: self.point_pos,
            point_color: self.point_color,
            point_axis: self.point_axis,
            point_dir: self.point_dir,
            spot_pos: self.spot_pos,
            spot_dir: self.spot_dir,
            spot_color: self.spot_color,
            light_count: self.light_count,
        }
    }

    /// Only `light`, in the colour levels the level is drawn in.
    fn only(&self, light: &OwnLight) -> Self {
        Self {
            ambient: light.ambient.extend(1.0),
            sun_dir: (-light.direction).try_normalize().unwrap_or(Vec3::Y).extend(0.0),
            sun_color: light.colour.extend(1.0),
            color_levels: self.color_levels,
            dither: self.dither,
            ..default()
        }
    }
}

fn build_uniform(frame: &FrameLighting, mat: &NosMaterial) -> NosMaterialUniform {
    let own = mat.own_light.map(|light| frame.only(&light));
    // The level's light is in the buffer all share: only a light of its own here.
    let own_light = own.unwrap_or_default();
    let frame = own.as_ref().unwrap_or(frame);
    let mut flags = frame.draw_flags;
    if mat.unlit {
        flags |= FLAG_UNLIT;
    }
    if mat.vertex_color_is_lighting {
        flags |= FLAG_VCOL_IS_LIGHTING;
    }
    if matches!(mat.alpha_mode, AlphaMode::Mask(_)) {
        flags |= FLAG_ALPHA_MASK;
    }
    if mat.alpha_mode == AlphaMode::Add {
        flags |= FLAG_ADD;
    }
    if lighting::see_through(mat) {
        flags |= FLAG_SEE_THROUGH;
    }
    let mut base_color = linear_vec4(mat.base_color);
    if mat.unlit && frame.bright_light {
        base_color = (base_color.truncate() * mat.glow_brightness.max(0.0).min(MOST_GLOW_BRIGHTNESS)).extend(base_color.w);
    }
    let sway = mat.sway.map_or_else(default, |sway| sway.packed());
    NosMaterialUniform {
        base_color,
        surface: Vec4::new(mat.roughness.clamp(0.0, 1.0), mat.metallic.clamp(0.0, 1.0), lighting::BOUNCED_LIGHT, frame.lightmap_texels),
        own_ambient: own_light.ambient,
        own_sun_dir: own_light.sun_dir,
        own_sun_color: own_light.sun_color,
        tiling: mat.tiling.extend(mat.scroll.x).extend(mat.scroll.y),
        flags,
        color_levels: frame.color_levels,
        dither: frame.dither,
        layer_tiling: mat.layers.as_ref().map_or_else(default, |layers| layers.packed()),
        sway: sway[0],
        sway_held: sway[1],
        crown: [mat.crown.matrix3.x_axis, mat.crown.matrix3.y_axis, mat.crown.matrix3.z_axis, mat.crown.translation].map(|v| Vec3::from(v).extend(0.0)),
    }
}

/// Gathers the level's light this frame, environment and dynamic lights, into the
/// buffer every material shares ([`LevelLight`]), and puts the Lighting Method in
/// use, the view mode and the player's Material Quality into every material, which
/// changes only those that differ (so a moving sun or a flickering light changes
/// no material). Lit per pixel, the lights are Bevy's ([`lighting`]) and none are
/// gathered here.
///
/// NOTE: lights are global (the first 8 visible dynamic lights). For big
/// levels, replace this with per-object nearest-light selection – see
/// docs/ROADMAP.md.
#[allow(clippy::too_many_arguments)]
fn sync_material_uniforms(
    env: time_of_day::EnvironmentNow,
    draw: Option<Res<draw_mode::DrawMode>>,
    show: Option<Res<draw_mode::ShowFlags>>,
    method: Option<Res<lighting::ActiveLightingMethod>>,
    lights: Query<(&NosPointLight, &GlobalTransform, &InheritedVisibility), Without<LightHidden>>,
    spots: Query<(&NosSpotLight, &GlobalTransform, &InheritedVisibility), Without<LightHidden>>,
    mut materials: ResMut<Assets<NosMaterial>>,
    bake: Option<Res<crate::bake::BakeSettings>>,
    settings: Option<Res<UserSettings>>,
    level_light: Option<ResMut<LevelLight>>,
) {
    let per_pixel = lighting::per_pixel(method);
    let quality = settings.map_or_else(default, |settings| settings.applied().material_quality);
    // Per-vertex lights: none when lit per pixel.
    let (lights, spots) = (lights.iter().filter(|_| !per_pixel), spots.iter().filter(|_| !per_pixel));
    let (mut spot_pos, mut spot_dir, mut spot_color, mut spot_groups) = (Vec4::ZERO, Vec4::ZERO, Vec4::ZERO, 0.0);
    if let Some((spot, transform, _)) = spots.into_iter().find(|(.., visible)| visible.get()) {
        spot_pos = transform.translation().extend(spot.range);
        spot_dir = transform.forward().extend(spot.angle.to_radians().cos());
        // Its Fade curve, never 0: that's no spot light.
        spot_color = (linear_rgb(spot.shining_colour()) * spot.intensity).extend(clamp_fade_curve(spot.fade_curve));
        spot_groups = spot.groups.bits() as f32;
    }
    let mut point_pos = [Vec4::ZERO; MAX_DYNAMIC_LIGHTS];
    let mut point_color = [Vec4::ZERO; MAX_DYNAMIC_LIGHTS];
    let mut point_axis = [Vec4::ZERO; MAX_DYNAMIC_LIGHTS];
    let mut point_dir = [Vec4::ZERO; MAX_DYNAMIC_LIGHTS];
    let mut count = 0usize;
    for (light, transform, visibility) in lights {
        if !visibility.get() || light.mode == LightMobility::Baked {
            continue;
        }
        if count >= MAX_DYNAMIC_LIGHTS {
            break;
        }
        let lamp = Lamp::new(light, transform);
        point_pos[count] = lamp.position.extend(lamp.range);
        point_color[count] = lamp.color.extend(lamp.groups.bits() as f32);
        point_axis[count] = lamp.axis.extend(lamp.curve);
        point_dir[count] = lamp.forward.extend(lamp.edge);
        count += 1;
    }

    let fog_shown = fog_shown(&env, draw.as_deref(), show.as_deref());
    let draw = draw.map_or_else(default, |d| *d);
    let sun_dir = (-env.sun_direction).try_normalize().unwrap_or(Vec3::Y);
    let frame = FrameLighting {
        ambient: (linear_rgb(env.ambient_color) * env.ambient_intensity).extend(1.0),
        sun_dir: sun_dir.extend(spot_groups),
        sun_color: (linear_rgb(env.sun_color) * env.sun_intensity).extend(1.0),
        // Its alpha: the height it thins out from.
        fog_color: linear_rgb(env.fog_color).extend(env.fog_height),
        fog_params: Vec4::new(
            env.fog_start,
            env.fog_end,
            if fog_shown { env.fog_strength.clamp(0.0, 1.0) } else { 0.0 },
            env.fog_thinning.max(0.0),
        ),
        point_pos,
        point_color,
        point_axis,
        point_dir,
        spot_pos,
        spot_dir,
        spot_color,
        light_count: count as u32,
        color_levels: env.color_levels,
        dither: if env.dither { 1.0 } else { 0.0 },
        draw_flags: draw.index() << DRAW_MODE_SHIFT,
        bright_light: per_pixel && draw.shows_bright_light(),
        lightmap_texels: bake.map_or(0.0, |b| b.lightmap_texels_per_metre),
    };

    if let Some(mut level_light) = level_light {
        level_light.set_if_neq(LevelLight(frame.level_light()));
    }

    // Only touch materials whose uniform actually changed (get_mut marks the
    // asset as modified and triggers a GPU re-upload).
    let stale: Vec<AssetId<NosMaterial>> = materials
        .iter()
        .filter(|(_, m)| m.uniform != build_uniform(&frame, m) || m.per_pixel != lit_per_pixel(m, per_pixel) || m.quality != quality_of(m, quality))
        .map(|(id, _)| id)
        .collect();
    for id in stale {
        if let Some(mat) = materials.get_mut(id) {
            mat.uniform = build_uniform(&frame, mat);
            mat.per_pixel = lit_per_pixel(mat, per_pixel);
            mat.quality = quality_of(mat, quality);
        }
    }
}

/// The Material Quality a material is drawn at, the player's being `quality`: theirs if its
/// blocks choose by it, else as it is (nothing to compile again).
fn quality_of(material: &NosMaterial, quality: crate::material::MaterialQuality) -> crate::material::MaterialQuality {
    match material.graph.as_ref().is_some_and(|graph| graph.by_quality) {
        true => quality,
        false => material.quality,
    }
}

/// Whether a material is lit per pixel, the picture being lit so if `per_pixel`: as its own
/// light says, if it has one that says ([`OwnLight::method`]).
fn lit_per_pixel(material: &NosMaterial, per_pixel: bool) -> bool {
    material.own_light.and_then(|light| light.method).map_or(per_pixel, |method| method == lighting::LightingMethod::PerPixel)
}

/// Add to an entity to stop its `StandardMaterial` being converted.
#[derive(Component, Default, Clone, Copy)]
pub struct KeepStandardMaterial;

/// Models' `StandardMaterial`s (from glTF) as [`NosMaterial`]s: their texture,
/// colour, glow, transparency, roughness and metalness, and their normal and
/// roughness / metal maps for per-pixel lighting. A mesh with a normal map but
/// no tangents gets them (Bevy's glTF loader makes them too; this covers
/// meshes it couldn't).
#[allow(clippy::type_complexity)]
pub(crate) fn convert_gltf_materials(
    mut commands: Commands,
    settings: Res<NosRenderSettings>,
    query: Query<
        (Entity, &MeshMaterial3d<StandardMaterial>, Option<&Mesh3d>),
        (
            Added<MeshMaterial3d<StandardMaterial>>,
            Without<KeepStandardMaterial>,
        ),
    >,
    std_materials: Res<Assets<StandardMaterial>>,
    mut nos_materials: ResMut<Assets<NosMaterial>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut cache: Local<HashMap<AssetId<StandardMaterial>, Handle<NosMaterial>>>,
    mut changed: EventReader<AssetEvent<StandardMaterial>>,
) {
    // A model's file changed while the editor runs: its materials anew.
    for event in changed.read() {
        if let AssetEvent::Modified { id } = event {
            cache.remove(id);
        }
    }
    if !settings.convert_gltf_materials {
        return;
    }
    for (entity, std_handle, mesh) in &query {
        let id = std_handle.0.id();
        let handle = if let Some(h) = cache.get(&id) {
            h.clone()
        } else {
            let Some(std) = std_materials.get(id) else {
                continue;
            };
            let h = nos_materials.add(from_standard(std));
            cache.insert(id, h.clone());
            h
        };
        let normal_mapped = nos_materials.get(&handle).is_some_and(|m| m.normal_map.is_some());
        if let Some(mesh) = mesh.filter(|_| normal_mapped) {
            add_tangents(&mut meshes, &mesh.0);
        }
        commands
            .entity(entity)
            .remove::<MeshMaterial3d<StandardMaterial>>()
            .insert(MeshMaterial3d(handle));
    }
}

/// A model's material as Bevy reads it from its file, as ours.
pub(crate) fn from_standard(std: &StandardMaterial) -> NosMaterial {
    // Emission in Blender means it glows: neon, screens, lamp shades.
    let glow = LinearRgba {
        alpha: 1.0,
        ..std.emissive
    };
    let glows = glow != LinearRgba::BLACK;
    NosMaterial {
        texture: std.base_color_texture.clone(),
        base_color: if glows { glow.into() } else { std.base_color },
        unlit: std.unlit || glows,
        alpha_mode: std.alpha_mode,
        roughness: std.perceptual_roughness,
        metallic: std.metallic,
        normal_map: std.normal_map_texture.clone(),
        metallic_roughness_map: std.metallic_roughness_texture.clone(),
        ..default()
    }
}

/// Gives a mesh tangents (the mikktspace way, as Blender's) if it has none,
/// so a normal map can be read on it. Looked at first: `get_mut` alone marks
/// the mesh changed, which uploads it again.
pub(crate) fn add_tangents(meshes: &mut Assets<Mesh>, mesh: &Handle<Mesh>) {
    if !meshes.get(mesh).is_some_and(|m| m.attribute(Mesh::ATTRIBUTE_TANGENT).is_none()) {
        return;
    }
    if let Some(mesh) = meshes.get_mut(mesh) {
        if let Err(error) = mesh.generate_tangents() {
            warn!("A model's normal map isn't used: its mesh has no tangents and none could be made ({error})");
        }
    }
}

// ---------------------------------------------------------------------------
// Low resolution render target + camera
// ---------------------------------------------------------------------------

/// The picture the game camera renders into, sized for where it's shown, and the
/// screen it's shown on.
#[derive(Resource, Clone, Debug)]
pub struct NosRenderTarget {
    /// The 3D picture.
    pub image: Handle<Image>,
    /// The picture's size in pixels: [`picture_size`] of `shown_at` and `scale`.
    pub size: UVec2,
    /// The size it's shown at, in screen pixels: the window's, or the editor
    /// viewport's. Set by whoever shows it ([`NosPresentPlugin`], the editor).
    pub shown_at: UVec2,
    /// Picture pixels per screen pixel: the render scale in use, 0.1 to 1.
    pub scale: f32,
    /// The screen: `shown_at` pixels whatever the render scale, drawn by the
    /// [`NosScreenCamera`]. The 3D picture is stretched over it (big sharp pixels
    /// at a low render scale) and screen widgets are drawn on top at its own size,
    /// as Unreal draws UMG at the window's resolution whatever
    /// `r.ScreenPercentage` is. It's what the player sees: shown in the window by
    /// [`NosPresentPlugin`], in the viewport by the editor.
    pub screen: Handle<Image>,
}

/// The camera drawing the screen ([`NosRenderTarget::screen`]): the 3D picture,
/// and over it the widgets on the player's screen.
#[derive(Component, Default, Clone, Copy, Debug)]
pub struct NosScreenCamera;

/// The 3D picture where the screen shows it, behind the game's widgets.
#[derive(Component)]
pub(crate) struct PictureOnScreen;

/// Marker for cameras rendering the PS2 scene.
#[derive(Component, Default, Clone, Copy)]
pub struct NosCamera;

/// Before anything shows the picture.
const FIRST_SIZE: UVec2 = UVec2::new(1280, 720);

/// The picture for a screen of `shown_at` pixels at render scale `scale`: at least
/// one pixel each way, at most 8192 (the most a graphics card is sure to take).
pub fn picture_size(shown_at: UVec2, scale: f32) -> UVec2 {
    let scale = crate::project::clamp_render_scale(scale);
    (shown_at.as_vec2() * scale).round().as_uvec2().clamp(UVec2::ONE, UVec2::splat(8192))
}

impl NosRenderTarget {
    /// Shows the picture at `shown_at` screen pixels with `scale`; changes
    /// nothing (and so wakes nothing) when that's how it already is.
    pub fn show_at(target: &mut ResMut<Self>, shown_at: UVec2, scale: f32) {
        if target.shown_at != shown_at || target.scale != scale {
            target.shown_at = shown_at;
            target.scale = scale;
        }
    }

    /// The screen picture's size: where it's shown, in its real pixels.
    pub fn screen_size(&self) -> UVec2 {
        picture_size(self.shown_at, 1.0)
    }
}

fn resize_render_target(mut target: ResMut<NosRenderTarget>, mut images: ResMut<Assets<Image>>) {
    // Looked at first: `get_mut` alone marks the picture changed, which uploads
    // it again.
    let resize = |images: &mut Assets<Image>, image: &Handle<Image>, size: UVec2| {
        if !images.get(image).is_some_and(|i| i.size() != size) {
            return;
        }
        if let Some(image) = images.get_mut(image) {
            image.resize(Extent3d { width: size.x, height: size.y, depth_or_array_layers: 1 });
        }
    };
    resize(&mut images, &target.screen, target.screen_size());
    let wanted = picture_size(target.shown_at, target.scale);
    if target.size == wanted {
        return;
    }
    target.size = wanted;
    resize(&mut images, &target.image, wanted);
}

/// A picture cameras draw into, `size` pixels, black.
pub(crate) fn camera_picture(size: UVec2) -> Image {
    let size = Extent3d { width: size.x, height: size.y, depth_or_array_layers: 1 };
    let mut image = Image::new_fill(
        size,
        TextureDimension::D2,
        &[0, 0, 0, 255],
        TextureFormat::Bgra8UnormSrgb,
        RenderAssetUsages::default(),
    );
    image.texture_descriptor.usage =
        TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST | TextureUsages::COPY_SRC | TextureUsages::RENDER_ATTACHMENT;
    image.sampler = ImageSampler::nearest();
    image
}

fn create_render_target(mut commands: Commands, mut images: ResMut<Assets<Image>>) {
    commands.insert_resource(NosRenderTarget {
        image: images.add(camera_picture(FIRST_SIZE)),
        size: FIRST_SIZE,
        shown_at: FIRST_SIZE,
        scale: 1.0,
        screen: images.add(camera_picture(FIRST_SIZE)),
    });
}

/// After the 3D pictures (order 0, security cameras below), before the window's.
const SCREEN_ORDER: isize = 5;

/// The camera drawing the screen, and the 3D picture stretched over it, behind
/// any widget.
fn spawn_screen_camera(mut commands: Commands, target: Res<NosRenderTarget>) {
    let camera = commands
        .spawn((
            Name::new("Screen Camera"),
            NosScreenCamera,
            Camera2d,
            Camera {
                order: SCREEN_ORDER,
                target: RenderTarget::Image(target.screen.clone().into()),
                clear_color: ClearColorConfig::Custom(Color::BLACK),
                ..default()
            },
            Msaa::Off,
        ))
        .id();
    commands.spawn((
        Name::new("3D Picture"),
        PictureOnScreen,
        ImageNode::new(target.image.clone()),
        Node {
            width: Val::Percent(100.0),
            height: Val::Percent(100.0),
            position_type: PositionType::Absolute,
            ..default()
        },
        UiTargetCamera(camera),
        GlobalZIndex(i32::MIN),
        Pickable::IGNORE,
    ));
}

/// Components for a camera that renders the PS2 scene into the low-res target.
pub fn nos_camera(target: &NosRenderTarget, env: &NosEnvironment) -> impl Bundle {
    (
        NosCamera,
        Camera3d::default(),
        Camera {
            target: RenderTarget::Image(target.image.clone().into()),
            clear_color: ClearColorConfig::Custom(env.fog_color),
            ..default()
        },
        Projection::from(PerspectiveProjection {
            fov: 60f32.to_radians(),
            near: 0.1,
            far: 500.0,
            ..default()
        }),
        Msaa::Off,
        Tonemapping::None,
        RenderLayers::from_layers(&[0, sky::SKY_LAYER, EDITOR_LAYER]),
    )
}

/// Things only the game camera shows, not security cameras: the editor's lines.
pub const EDITOR_LAYER: usize = 2;

/// Behind everything: the fog's colour, black when drawing wireframes or such.
fn sync_clear_color(
    env: time_of_day::EnvironmentNow,
    draw: Res<draw_mode::DrawMode>,
    mut cameras: Query<&mut Camera, With<NosCamera>>,
) {
    if !env.is_changed() && !draw.is_changed() {
        return;
    }
    let behind = if draw.shows_air() { env.fog_color } else { Color::BLACK };
    for mut camera in &mut cameras {
        camera.clear_color = ClearColorConfig::Custom(behind);
    }
}

/// For standalone games: shows the screen ([`NosRenderTarget::screen`]: the 3D
/// picture at the window's size times the render scale, and screen widgets at
/// the window's own size) over the whole window. (The editor shows it inside its
/// viewport panel instead.)
///
/// The window follows the player's settings ([`UserSettings`]: window mode,
/// resolution, vsync, frame rate limit), when it opens and each time game code
/// applies others.
///
/// `--screenshot out.png [--frames N]` saves the window at frame N (90 by
/// default), or once the light is baked if later, and quits, to check a game
/// from a terminal.
pub struct NosPresentPlugin;

impl Plugin for NosPresentPlugin {
    fn build(&self, app: &mut App) {
        crate::settings::set_up_window(app.world_mut());
        app.add_systems(Startup, spawn_present_camera)
            .add_systems(PreUpdate, fill_window)
            .add_systems(Update, crate::settings::apply_to_window.after(crate::settings::WindowSizeSet))
            .add_systems(Last, crate::settings::limit_frame_rate);
        let args: Vec<String> = std::env::args().collect();
        let after = |flag: &str| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).cloned();
        if let Some(path) = after("--screenshot") {
            let frames = after("--frames").and_then(|f| f.parse().ok()).unwrap_or(90);
            let shot = move |mut commands: Commands,
                             (mut frame, mut due, mut taken): (Local<u32>, Local<Option<std::time::Instant>>, Local<bool>),
                             baking: crate::bake::BakeStatus| {
                *frame = frame.saturating_add(1);
                if *taken || *frame < frames || baking.holds_picture(&mut due) {
                    return;
                }
                *taken = true;
                commands
                    .spawn(bevy::render::view::screenshot::Screenshot::primary_window())
                    .observe(bevy::render::view::screenshot::save_to_disk(path.clone()))
                    .observe(|_: Trigger<bevy::render::view::screenshot::ScreenshotCaptured>, mut exit: EventWriter<AppExit>| {
                        exit.write(AppExit::Success);
                    });
            };
            app.add_systems(Update, shot);
        }
    }
}

/// The picture follows the window's size, in its real pixels, and the render scale.
fn fill_window(
    windows: Query<&Window, With<bevy::window::PrimaryWindow>>,
    settings: Option<Res<UserSettings>>,
    mut target: ResMut<NosRenderTarget>,
) {
    let Ok(window) = windows.single() else { return };
    let size = UVec2::new(window.physical_width(), window.physical_height());
    let scale = settings.map_or(1.0, |s| s.applied().render_scale);
    NosRenderTarget::show_at(&mut target, size, scale);
}

fn spawn_present_camera(mut commands: Commands, target: Res<NosRenderTarget>) {
    commands.spawn((
        Name::new("Present Camera"),
        Camera2d,
        Camera {
            order: 10,
            ..default()
        },
        Msaa::Off,
        IsDefaultUiCamera,
    ));
    commands.spawn((
        Name::new("Present Image"),
        ImageNode::new(target.screen.clone()),
        Node {
            width: Val::Percent(100.0),
            height: Val::Percent(100.0),
            ..default()
        },
    ));
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::render::render_resource::Face;

    /// Backs of faces are left out of what ambient occlusion looks at, as of the
    /// picture (or they'd be holes in it), and only there: not of shadow maps,
    /// and the picture's own drawing is as Bevy sets it.
    #[test]
    fn backs_are_no_holes_in_the_picture() {
        let drawn = |before: Option<Face>, key: MeshPipelineKey, both_sides: bool| {
            let mut primitive = PrimitiveState { cull_mode: before, ..default() };
            leave_out_backs(&mut primitive, key, leaves::SurfaceLeaves { both_sides, ..default() });
            primitive.cull_mode
        };
        let sides = |before, key| drawn(before, key, false);
        let looked_at = MeshPipelineKey::DEPTH_PREPASS | MeshPipelineKey::NORMAL_PREPASS;
        assert_eq!(sides(None, looked_at), Some(Face::Back));
        assert_eq!(sides(None, looked_at | MeshPipelineKey::MAY_DISCARD), Some(Face::Back), "cut-outs too");
        let shadow_map = MeshPipelineKey::DEPTH_PREPASS;
        assert_eq!(sides(None, shadow_map), None);
        assert_eq!(sides(None, shadow_map | MeshPipelineKey::UNCLIPPED_DEPTH_ORTHO), None, "the sun's");
        assert_eq!(sides(Some(Face::Back), MeshPipelineKey::empty()), Some(Face::Back));
        for key in [looked_at, shadow_map, MeshPipelineKey::empty()] {
            assert_eq!(drawn(Some(Face::Back), key, true), None, "leaves with both sides");
        }
    }

    /// Glass, glows and particles aren't in what ambient occlusion looks at, so
    /// their shader is told to leave it alone; solid ones and cut-outs aren't.
    #[test]
    fn see_through_surfaces_are_told_to_the_shader() {
        let told = |alpha_mode| {
            let material = NosMaterial { alpha_mode, ..default() };
            build_uniform(&FrameLighting::default(), &material).flags & FLAG_SEE_THROUGH != 0
        };
        for glass in [AlphaMode::Blend, AlphaMode::Premultiplied, AlphaMode::Add, AlphaMode::Multiply] {
            assert!(told(glass), "{glass:?}");
        }
        assert!(!told(AlphaMode::Opaque) && !told(AlphaMode::Mask(0.5)));
    }

    /// Only lit per pixel, and only what glows: the default look isn't changed.
    #[test]
    fn glow_brightness_counts_only_for_what_glows_lit_per_pixel() {
        let red = |unlit, glow_brightness, bright_light| {
            let material = NosMaterial { base_color: Color::linear_rgba(0.5, 0.0, 0.0, 0.25), unlit, glow_brightness, ..default() };
            let frame = FrameLighting { bright_light, ..default() };
            let color = build_uniform(&frame, &material).base_color;
            assert_eq!(color.w, 0.25, "no less see-through");
            color.x
        };
        assert_eq!(red(true, 6.0, true), 3.0);
        assert_eq!(red(true, 6.0, false), 0.5, "lit per vertex");
        assert_eq!(red(false, 6.0, true), 0.5, "lit by lamps");
        assert_eq!((red(true, f32::NAN, true), red(true, -1.0, true)), (0.0, 0.0), "nonsense written by hand");
        assert_eq!(red(true, 1e9, true), 0.5 * MOST_GLOW_BRIGHTNESS);
    }

    /// The cut-out shadow shader reads the same material as the main one.
    #[test]
    fn cutout_shadows_read_the_same_material() {
        let block = |source: &str| {
            let start = source.find("struct NosMaterial {").expect("the material's struct");
            let end = start + source[start..].find("};").unwrap();
            source[start..end].to_owned()
        };
        let main = block(include_str!("nos_vertex_lit.wgsl"));
        let cutout = block(include_str!("nos_cutout_shadow.wgsl"));
        assert_eq!(main, cutout, "nos_cutout_shadow.wgsl's NosMaterial must match nos_vertex_lit.wgsl's");
        assert!(include_str!("nos_cutout_shadow.wgsl").contains(&format!("FLAG_ALPHA_MASK: u32 = {FLAG_ALPHA_MASK}u")));
        assert!(matches!(NosMaterial::prepass_fragment_shader(), ShaderRef::Handle(_)), "Bevy's own would read a standard material");

        // And leaves out the same pixels of what fades out with distance.
        let pattern = |source: &str| {
            let start = source.find("fn bayer4(").expect("the dither's pattern");
            source[start..start + source[start..].find("\n}").unwrap()].to_owned()
        };
        let [main, cutout] = [include_str!("nos_vertex_lit.wgsl"), include_str!("nos_cutout_shadow.wgsl")];
        assert_eq!(pattern(main), pattern(cutout));
        assert!(main.contains("f32(in.gone) > bayer4(in.clip_position.xy) * 16.0"));
        assert!(cutout.contains("f32(in.visibility_range_dither) > bayer4(in.position.xy) * 16.0"));
    }

    /// naga_oil takes any word an import is used by for that import, a field
    /// of ours too, whichever lighting method (`material.ambient` with
    /// `bevy_pbr::ambient` imported): the shader then waits forever for a
    /// module and nothing is drawn, with no error. A word WGSL keeps for
    /// itself (`from`) is only found when drawn too, some only per pixel.
    #[test]
    fn shaders_use_no_name_they_cannot() {
        let particles = include_str!("../particles/gpu_particles.wgsl");
        for source in [include_str!("nos_vertex_lit.wgsl"), include_str!("nos_cutout_shadow.wgsl"), include_str!("wind.wgsl"), particles] {
            let mut names = Vec::new();
            for block in source.split("#import").skip(1) {
                // To the line's end, or to the `}` closing its first `{`.
                let line_end = block.find('\n').unwrap_or(block.len());
                let mut end = line_end;
                if block[..line_end].contains('{') {
                    let mut depth = 0;
                    for (i, c) in block.char_indices() {
                        depth += match c { '{' => 1, '}' => -1, _ => 0 };
                        if c == '}' && depth == 0 {
                            end = i;
                            break;
                        }
                    }
                }
                for item in block[..end].split([',', '{', '}', '\n']).map(str::trim).filter(|i| !i.starts_with("//")) {
                    // `bevy_pbr::` before a `{` leaves an empty last word.
                    let name = item.rsplit(" as ").next().unwrap().rsplit("::").next().unwrap().trim();
                    if !name.is_empty() {
                        names.push(name.to_owned());
                    }
                }
            }
            let word_char = |c: char| c.is_alphanumeric() || c == '_';
            for name in &names {
                let field = format!(".{name}");
                let used_as_field = source.match_indices(&field).any(|(i, _)| !source[i + field.len()..].starts_with(word_char));
                assert!(!used_as_field, "`{name}` is imported and a field: import it `as` another name");
            }
            if source.contains("PER_PIXEL") {
                for name in ["pbr_ambient", "lights", "shadows", "view"] {
                    assert!(names.iter().any(|n| n == name), "{name} in {names:?}");
                }
            }
            for word in ["from", "self", "match", "use", "mod", "impl", "move", "where"] {
                for declared in ["let", "var", "const", "fn"] {
                    assert!(!source.contains(&format!("{declared} {word} ")) && !source.contains(&format!("{declared} {word}:")), "`{word}` is kept by WGSL");
                }
            }
        }
        assert!(include_str!("nos_vertex_lit.wgsl").contains("ambient as pbr_ambient"));
    }

    #[test]
    fn texture_and_model_switches_follow_the_project() {
        assert_eq!(NosRenderSettings::from_project(&ProjectRendering::default()), NosRenderSettings::default(), "the same defaults");
        let mut app = App::new();
        app.insert_resource(ProjectSettings::default()).insert_resource(NosRenderSettings::default());
        app.add_systems(Update, follow_project_rendering.run_if(resource_exists_and_changed::<ProjectSettings>));
        app.update();
        let rendering = &mut app.world_mut().resource_mut::<ProjectSettings>().rendering;
        rendering.mipmaps = false;
        rendering.convert_gltf_materials = false;
        app.update();
        let settings = app.world().resource::<NosRenderSettings>();
        assert!(!settings.mipmaps && !settings.convert_gltf_materials && settings.force_nearest_textures, "{settings:?}");
    }

    #[test]
    fn the_picture_is_where_its_shown_times_the_render_scale() {
        let hd = UVec2::new(1920, 1080);
        assert_eq!(picture_size(hd, 1.0), hd, "off by default: the screen's own size");
        assert_eq!(picture_size(hd, 0.5), UVec2::new(960, 540));
        assert_eq!(picture_size(UVec2::new(3840, 2160), 0.25), UVec2::new(960, 540), "4K");
        assert_eq!(picture_size(UVec2::new(2560, 1080), 1.0), UVec2::new(2560, 1080), "21:9");
        assert_eq!(picture_size(hd, 0.0), UVec2::new(192, 108), "kept to 0.1 or more");
        assert_eq!(picture_size(hd, 4.0), hd, "and to 1 or less");
        assert_eq!(picture_size(UVec2::ZERO, 1.0), UVec2::ONE, "a minimised window");
    }

    #[test]
    fn the_picture_is_resized_when_shown_at_another_size() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default()))
            .init_asset::<Image>()
            .add_systems(PreStartup, create_render_target)
        .add_systems(Startup, spawn_screen_camera)
            .add_systems(Update, resize_render_target.run_if(resource_changed::<NosRenderTarget>));
        app.update();
        let image_size = |app: &App| {
            let target = app.world().resource::<NosRenderTarget>();
            app.world().resource::<Assets<Image>>().get(&target.image).unwrap().size()
        };
        assert_eq!(image_size(&app), FIRST_SIZE);

        let mut target = app.world_mut().resource_mut::<NosRenderTarget>();
        target.shown_at = UVec2::new(2560, 1440);
        target.scale = 0.25;
        app.update();
        assert_eq!(app.world().resource::<NosRenderTarget>().size, UVec2::new(640, 360));
        assert_eq!(image_size(&app), UVec2::new(640, 360));
    }

    #[test]
    fn the_screen_is_the_size_its_shown_at_whatever_the_render_scale() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default()))
            .init_asset::<Image>()
            .add_systems(PreStartup, create_render_target)
            .add_systems(Update, resize_render_target.run_if(resource_changed::<NosRenderTarget>));
        app.update();
        let screen_size = |app: &App| {
            let target = app.world().resource::<NosRenderTarget>();
            app.world().resource::<Assets<Image>>().get(&target.screen).unwrap().size()
        };
        assert_eq!(screen_size(&app), FIRST_SIZE);

        let mut target = app.world_mut().resource_mut::<NosRenderTarget>();
        target.shown_at = UVec2::new(1920, 1080);
        target.scale = 0.4;
        app.update();
        let target = app.world().resource::<NosRenderTarget>();
        assert_eq!(target.size, UVec2::new(768, 432), "the 3D picture's big pixels");
        assert_eq!(target.screen_size(), UVec2::new(1920, 1080));
        assert_eq!(screen_size(&app), UVec2::new(1920, 1080), "widgets drawn at the screen's own size");

        // Only the render scale changes: the screen stays, and isn't sent to
        // the graphics card again.
        app.world_mut().resource_mut::<NosRenderTarget>().scale = 1.0;
        app.world_mut().resource_mut::<Events<AssetEvent<Image>>>().clear();
        app.update();
        app.update();
        assert_eq!(app.world().resource::<NosRenderTarget>().size, UVec2::new(1920, 1080));
        assert_eq!(screen_size(&app), UVec2::new(1920, 1080));
        let screen = app.world().resource::<NosRenderTarget>().screen.id();
        let events = app.world().resource::<Events<AssetEvent<Image>>>();
        let touched = events.get_cursor().read(events).any(|e| e.is_modified(screen));
        assert!(!touched, "the screen picture wasn't touched");
    }

    #[test]
    fn materials_follow_the_lighting_method_and_gather_no_lights_per_pixel() {
        use lighting::{ActiveLightingMethod, LightingMethod};
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default()))
            .init_asset::<NosMaterial>()
            .init_resource::<NosEnvironment>()
            .insert_resource(ActiveLightingMethod(LightingMethod::PerVertex))
            .init_resource::<LevelLight>()
            .add_systems(Update, sync_material_uniforms);
        let material = app.world_mut().resource_mut::<Assets<NosMaterial>>().add(NosMaterial { roughness: 0.8, ..default() });
        let level = |app: &App| app.world().resource::<LevelLight>().0;
        let shown = (GlobalTransform::default(), InheritedVisibility::VISIBLE);
        app.world_mut().spawn((NosPointLight::default(), shown));
        app.world_mut().spawn((NosSpotLight::default(), shown));
        let get = |app: &App| app.world().resource::<Assets<NosMaterial>>().get(&material).unwrap().clone();
        app.update();
        let lit = get(&app);
        assert!(!lit.per_pixel && !NosMaterialKey::from(&lit).per_pixel, "per vertex: the PS2 shader");
        assert_eq!((level(&app).light_count, level(&app).spot_color.w), (1, FADE_CURVE), "the lights per vertex, the spot's Fade curve");

        app.world_mut().resource_mut::<ActiveLightingMethod>().0 = LightingMethod::PerPixel;
        app.update();
        let lit = get(&app);
        assert!(lit.per_pixel && NosMaterialKey::from(&lit).per_pixel, "its own shader");
        assert_eq!((level(&app).light_count, level(&app).spot_color), (0, Vec4::ZERO), "Bevy's lights instead");
        assert_eq!(lit.uniform.surface.x, 0.8, "its roughness");

        app.world_mut().resource_mut::<ActiveLightingMethod>().0 = LightingMethod::PerVertex;
        app.update();
        assert!(!get(&app).per_pixel && level(&app).light_count == 1, "and back");
    }

    /// A sun that moves and a light that flickers, every frame, change the light all
    /// materials share ([`LevelLight`]) and no material: Bevy would prepare each one
    /// again and send every mesh showing one to the graphics card (roadmap item 47).
    /// A material lit by a light of its own keeps that light in its own uniform.
    #[test]
    fn a_moving_sun_and_a_flickering_light_change_no_material() {
        use lighting::{ActiveLightingMethod, LightingMethod};
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default()))
            .init_asset::<NosMaterial>()
            .init_resource::<NosEnvironment>()
            .init_resource::<LevelLight>()
            .insert_resource(ActiveLightingMethod(LightingMethod::PerVertex))
            .add_systems(Update, sync_material_uniforms);
        let mut materials = app.world_mut().resource_mut::<Assets<NosMaterial>>();
        let plain = materials.add(NosMaterial::default());
        let light = OwnLight { direction: Vec3::NEG_Y, colour: Vec3::ONE, ambient: Vec3::splat(0.2), method: None };
        let own = materials.add(NosMaterial { own_light: Some(light), ..default() });
        let lamp = app.world_mut().spawn((NosPointLight::default(), GlobalTransform::default(), InheritedVisibility::VISIBLE)).id();
        app.update();
        let own_uniform = app.world().resource::<Assets<NosMaterial>>().get(&own).unwrap().uniform;
        assert_eq!((own_uniform.own_sun_dir.y, own_uniform.own_ambient.x), (1.0, 0.2), "its own light, towards it");
        let plain_uniform = app.world().resource::<Assets<NosMaterial>>().get(&plain).unwrap().uniform;
        assert_eq!(plain_uniform.own_sun_color, Vec4::ZERO, "the level's light isn't in the material");

        let mut cursor = app.world().resource::<Events<AssetEvent<NosMaterial>>>().get_cursor();
        let _ = cursor.read(app.world().resource::<Events<AssetEvent<NosMaterial>>>()).count();
        for frame in 1..=5 {
            let turned = Quat::from_rotation_z(frame as f32 * 0.1) * Vec3::new(0.3, -1.0, 0.2);
            app.world_mut().resource_mut::<NosEnvironment>().sun_direction = turned;
            app.world_mut().get_mut::<NosPointLight>(lamp).unwrap().intensity = frame as f32;
            let before = app.world().resource::<LevelLight>().0;
            app.update();
            let now = app.world().resource::<LevelLight>().0;
            assert!(now.sun_dir != before.sun_dir && now.point_color[0] != before.point_color[0], "the shared light follows, frame {frame}");
        }
        let events = app.world().resource::<Events<AssetEvent<NosMaterial>>>();
        let changed: Vec<_> = cursor.read(events).filter(|event| matches!(event, AssetEvent::Modified { .. })).collect();
        assert!(changed.is_empty(), "no material changed: {changed:?}");
    }

    /// The player's Material Quality reaches the shader of blocks with By Quality, and
    /// only theirs: blocks without one and plain materials keep their pipeline and
    /// aren't sent to the graphics card again.
    #[test]
    fn the_players_material_quality_compiles_again_only_blocks_that_choose_by_it() {
        use crate::{material::MaterialQuality, settings::ScreenSettings};
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default()))
            .init_asset::<NosMaterial>()
            .init_resource::<NosEnvironment>()
            .insert_resource(UserSettings::new(ScreenSettings::default(), None))
            .add_systems(Update, sync_material_uniforms);
        let blocks = |key, by_quality| Some(GraphShader { key, code: "".into(), by_quality });
        let mut materials = app.world_mut().resource_mut::<Assets<NosMaterial>>();
        let choosing = materials.add(NosMaterial { graph: blocks(7, true), ..default() });
        let not_choosing = materials.add(NosMaterial { graph: blocks(8, false), ..default() });
        let plain = materials.add(NosMaterial::default());
        let all = [&choosing, &not_choosing, &plain];
        let get = |app: &App, handle: &Handle<NosMaterial>| app.world().resource::<Assets<NosMaterial>>().get(handle).unwrap().clone();
        app.update();
        let keys = all.map(|handle| NosMaterialKey::from(&get(&app, handle)));
        assert!(all.iter().all(|handle| get(&app, handle).quality == MaterialQuality::High), "High as the player's");

        let low = ScreenSettings { material_quality: MaterialQuality::Low, ..default() };
        app.insert_resource(UserSettings::new(low, None));
        app.world_mut().resource_mut::<Events<AssetEvent<NosMaterial>>>().clear();
        app.update();
        let (first, others) = (get(&app, &choosing), [&not_choosing, &plain].map(|handle| get(&app, handle)));
        assert_eq!(first.quality, MaterialQuality::Low, "the player's");
        assert_ne!(NosMaterialKey::from(&first), keys[0], "compiled again");
        for (material, before) in others.iter().zip(&keys[1..]) {
            assert_eq!(material.quality, MaterialQuality::High);
            assert_eq!(&NosMaterialKey::from(material), before, "the same pipeline");
        }
        let events = app.world().resource::<Events<AssetEvent<NosMaterial>>>();
        let modified: Vec<_> = all.iter().map(|handle| events.get_cursor().read(events).any(|e| e.is_modified(handle.id()))).collect();
        assert_eq!(modified, [true, false, false], "only the first sent again");

        // The switch goes into blocks' shaders only.
        assert_eq!(quality_def(7, MaterialQuality::Low), Some(crate::material::graph::QUALITY_DEFS[0]));
        assert_eq!(quality_def(7, MaterialQuality::Medium), Some(crate::material::graph::QUALITY_DEFS[1]));
        assert_eq!(quality_def(7, MaterialQuality::High), None);
        assert_eq!(quality_def(0, MaterialQuality::Low), None, "a plain material has none");
    }

    #[test]
    fn models_maps_are_kept_and_read_only_per_pixel() {
        use bevy::render::mesh::{Indices, PrimitiveTopology};
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default()))
            .init_asset::<Image>()
            .init_asset::<Mesh>()
            .init_asset::<StandardMaterial>()
            .init_asset::<NosMaterial>()
            .insert_resource(NosRenderSettings::default())
            .add_systems(Update, convert_gltf_materials);
        let world = app.world_mut();
        let mut images = world.resource_mut::<Assets<Image>>();
        let (normal, rough_metal) = (images.add(Image::default()), images.add(Image::default()));
        // As Blender exports a material with images plugged into Roughness and
        // Metallic: factors of 1, the numbers in the map.
        let std = StandardMaterial {
            normal_map_texture: Some(normal.clone()),
            metallic_roughness_texture: Some(rough_metal.clone()),
            perceptual_roughness: 1.0,
            metallic: 1.0,
            ..default()
        };
        let std = world.resource_mut::<Assets<StandardMaterial>>().add(std);
        // A square without tangents.
        let mesh = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
            .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 1.0, 0.0], [0.0, 1.0, 0.0]])
            .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, vec![[0.0, 0.0, 1.0]; 4])
            .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, vec![[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]])
            .with_inserted_indices(Indices::U32(vec![0, 1, 2, 0, 2, 3]));
        let mesh = world.resource_mut::<Assets<Mesh>>().add(mesh);
        let model = world.spawn((Mesh3d(mesh.clone()), MeshMaterial3d(std))).id();
        app.update();

        let world = app.world();
        let handle = world.get::<MeshMaterial3d<NosMaterial>>(model).expect("converted").0.clone();
        let material = world.resource::<Assets<NosMaterial>>().get(&handle).unwrap();
        assert_eq!(material.normal_map.as_ref(), Some(&normal));
        assert_eq!(material.metallic_roughness_map.as_ref(), Some(&rough_metal));
        assert_eq!((material.roughness, material.metallic), (1.0, 1.0), "times the map's, in the shader");
        let tangents = world.resource::<Assets<Mesh>>().get(&mesh).unwrap().attribute(Mesh::ATTRIBUTE_TANGENT);
        assert!(tangents.is_some(), "made for its normal map");

        // Per vertex the PS2 shader, maps or not; per pixel they're read.
        let mut key = NosMaterialKey::from(material);
        assert!(key.normal_map && !key.per_pixel);
        assert!(shader_defs(key, false).is_empty());
        assert!(shader_defs(key, true).is_empty(), "lit per vertex nothing changes, whatever the camera");
        key.per_pixel = true;
        assert_eq!(shader_defs(key, false), ["PER_PIXEL", "NOS_NORMAL_MAP"]);
        assert_eq!(shader_defs(key, true), ["PER_PIXEL", "NOS_NORMAL_MAP", "HIGH_RANGE"]);
        key.normal_map = false;
        assert_eq!(shader_defs(key, false), ["PER_PIXEL"]);
    }

    #[test]
    fn spot_lights_shine_forward_only() {
        let spot = NosPointLight { angle: Some(30.0), intensity: 1.0, ..default() };
        let lamp = Lamp::new(&spot, &GlobalTransform::IDENTITY);
        assert!(lamp.reaching(Vec3::NEG_Z).x > 0.5);
        assert_eq!(lamp.reaching(Vec3::Z), Vec3::ZERO);
        assert_eq!(lamp.reaching(Vec3::new(1.0, 0.0, -1.0)), Vec3::ZERO, "45 degrees off");
        assert_eq!(lamp.reaching(Vec3::NEG_Z * 100.0), Vec3::ZERO, "too far");

        let bulb = Lamp::new(&default(), &GlobalTransform::IDENTITY);
        assert_eq!(bulb.reaching(Vec3::Z), bulb.reaching(Vec3::NEG_Z));
    }
}
