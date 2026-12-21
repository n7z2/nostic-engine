//! The sky, as objects in the level: [`Sky`] (colours or a picture, stars, moon
//! or sun, lightning) and [`Clouds`] (a layer with a height and thickness). The
//! first visible one of each counts. A sky with a time of day looks as it does
//! then ([`time_of_day`](super::time_of_day)).

use bevy::{
    asset::embedded_asset,
    pbr::{MaterialPipeline, MaterialPipelineKey, MeshPipelineKey},
    prelude::*,
    render::{
        mesh::MeshVertexBufferLayoutRef,
        render_resource::{
            AsBindGroup, RenderPipelineDescriptor, ShaderRef, SpecializedMeshPipelineError,
        },
        view::{NoFrustumCulling, RenderLayers},
    },
};
use serde::{Deserialize, Serialize};

use super::{
    linear_rgb,
    time_of_day::{Day, DayNow, EnvironmentNow},
    NosEnvironment,
};
use crate::{
    level::{LevelObject, ObjectKind},
    shadows::Effect,
};

/// Only the game's cameras see this layer, not those for pictures of assets.
pub const SKY_LAYER: usize = 1;

const SHADER_PATH: &str = "embedded://nos_engine/render/sky.wgsl";

pub struct SkyPlugin;

impl Plugin for SkyPlugin {
    fn build(&self, app: &mut App) {
        embedded_asset!(app, "sky.wgsl");
        app.add_plugins(MaterialPlugin::<SkyMaterial> {
            prepass_enabled: false,
            shadows_enabled: false,
            ..default()
        })
        .add_systems(Update, update_sky);
    }
}

/// Colours are sRGB.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Sky {
    /// The time of day in hours, 0 to 24 (18.5 is half past six in the
    /// evening): the sky's colours, stars, sun and moon, and the level's
    /// light and fog, are then those of that time
    /// ([`time_of_day`](super::time_of_day)), `disc_height` and
    /// `disc_direction` being where the sun is at noon. `None`: as set here.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub time: Option<f32>,
    pub top: [f32; 3],
    pub horizon: [f32; 3],
    /// Below the horizon.
    pub ground: [f32; 3],
    /// A picture all around (twice as wide as high) instead of the colours,
    /// multiplied with `top`.
    pub texture: Option<String>,
    /// Degrees per second the picture turns.
    pub turn_speed: f32,
    /// 0 to 1.
    pub stars: f32,
    /// The moon or sun.
    pub disc_color: [f32; 3],
    /// Degrees from edge to edge; the real moon has 0.5. 0 for none.
    pub disc_size: f32,
    /// 0 to 1.
    pub disc_glow: f32,
    /// Degrees above the horizon.
    pub disc_height: f32,
    /// Degrees around; 0 is towards -Z.
    pub disc_direction: f32,
    /// How much of the level's fog covers the horizon; none without a Height Fog.
    pub haze: f32,
    /// Flashes per minute.
    pub lightning: f32,
}

impl Default for Sky {
    fn default() -> Self {
        Self::night()
    }
}

impl Sky {
    pub fn night() -> Self {
        Self {
            time: None,
            top: [0.02, 0.03, 0.08],
            horizon: [0.10, 0.12, 0.22],
            ground: [0.02, 0.02, 0.03],
            texture: None,
            turn_speed: 0.0,
            stars: 0.5,
            disc_color: [0.92, 0.94, 1.0],
            disc_size: 4.0,
            disc_glow: 0.3,
            disc_height: 28.0,
            disc_direction: 0.0,
            haze: 0.0,
            lightning: 0.0,
        }
    }

    pub fn day() -> Self {
        Self {
            top: [0.20, 0.42, 0.75],
            horizon: [0.70, 0.80, 0.88],
            ground: [0.30, 0.30, 0.28],
            stars: 0.0,
            disc_color: [1.0, 0.96, 0.82],
            disc_size: 3.0,
            disc_glow: 0.5,
            disc_height: 50.0,
            ..Self::night()
        }
    }

    pub fn dusk() -> Self {
        Self {
            top: [0.12, 0.12, 0.32],
            horizon: [0.85, 0.36, 0.20],
            ground: [0.08, 0.05, 0.06],
            stars: 0.15,
            disc_color: [1.0, 0.55, 0.25],
            disc_size: 5.0,
            disc_glow: 0.8,
            disc_height: 4.0,
            ..Self::night()
        }
    }

    pub fn storm() -> Self {
        Self {
            top: [0.05, 0.06, 0.08],
            horizon: [0.14, 0.16, 0.18],
            ground: [0.03, 0.03, 0.03],
            stars: 0.0,
            disc_size: 0.0,
            disc_glow: 0.0,
            haze: 0.4,
            lightning: 8.0,
            ..Self::night()
        }
    }

    /// Towards the moon or sun.
    pub fn disc_dir(&self) -> Vec3 {
        let turn = Quat::from_rotation_y(-self.disc_direction.to_radians())
            * Quat::from_rotation_x(self.disc_height.to_radians());
        turn * Vec3::NEG_Z
    }
}

/// A layer of clouds.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Clouds {
    /// Metres up where they start.
    pub height: f32,
    pub thickness: f32,
    /// How much of the sky they cover, 0 to 1.
    pub cover: f32,
    /// How see-through they are: low is mist.
    pub density: f32,
    /// Metres across, about.
    pub size: f32,
    /// Metres per second along X and Z.
    pub wind: [f32; 2],
    /// Where the moon or sun reaches them, and where it doesn't.
    pub color: [f32; 3],
    pub dark_color: [f32; 3],
    /// Steps through the layer per pixel: more is smoother and slower.
    pub steps: u32,
}

impl Default for Clouds {
    fn default() -> Self {
        Self {
            height: 120.0,
            thickness: 70.0,
            cover: 0.5,
            density: 1.0,
            size: 90.0,
            wind: [4.0, 1.5],
            color: [0.42, 0.45, 0.56],
            dark_color: [0.05, 0.06, 0.10],
            steps: 14,
        }
    }
}

impl Clouds {
    pub fn day() -> Self {
        Self { color: [1.0, 0.99, 0.96], dark_color: [0.50, 0.56, 0.66], ..default() }
    }

    pub fn storm() -> Self {
        Self {
            height: 70.0,
            cover: 0.85,
            density: 1.6,
            wind: [14.0, 6.0],
            color: [0.22, 0.24, 0.28],
            dark_color: [0.03, 0.035, 0.045],
            ..default()
        }
    }
}

mod uniform {
    #![allow(dead_code)] // from the derive
    use bevy::{math::Vec4, render::render_resource::ShaderType};

    /// Must match `Sky` in `sky.wgsl`, where the fields are explained.
    #[derive(Clone, Copy, Debug, Default, PartialEq, ShaderType)]
    pub struct SkyUniform {
        pub top: Vec4,
        pub horizon: Vec4,
        pub ground: Vec4,
        pub disc_dir: Vec4,
        pub disc_color: Vec4,
        pub haze: Vec4,
        pub extra: Vec4,
        pub cloud_shape: Vec4,
        pub cloud_move: Vec4,
        pub cloud_light: Vec4,
        pub cloud_dark: Vec4,
        pub screen: Vec4,
    }
}
use uniform::SkyUniform;

#[derive(Asset, TypePath, AsBindGroup, Clone, Debug)]
struct SkyMaterial {
    #[uniform(0)]
    uniform: SkyUniform,
    #[texture(1)]
    #[sampler(2)]
    texture: Option<Handle<Image>>,
}

impl Material for SkyMaterial {
    fn vertex_shader() -> ShaderRef {
        SHADER_PATH.into()
    }

    fn fragment_shader() -> ShaderRef {
        SHADER_PATH.into()
    }

    fn specialize(
        _: &MaterialPipeline<Self>,
        descriptor: &mut RenderPipelineDescriptor,
        _: &MeshVertexBufferLayoutRef,
        key: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        // It's seen from inside.
        descriptor.primitive.cull_mode = None;
        // Its colour levels come after tone mapping, when there is any.
        if let Some(fragment) = descriptor.fragment.as_mut().filter(|_| key.mesh_key.contains(MeshPipelineKey::HDR)) {
            fragment.shader_defs.push(super::picture::HIGH_RANGE.into());
        }
        Ok(())
    }
}

#[derive(Component)]
struct SkyBall;

fn color(c: [f32; 3]) -> Vec3 {
    linear_rgb(Color::srgb_from_array(c))
}

/// `day`: the sky's time of day, if it has one; `sky` is then its sky.
fn build_uniform(
    sky: Option<&Sky>,
    clouds: Option<&Clouds>,
    env: &NosEnvironment,
    day: Option<&Day>,
    time: f32,
) -> SkyUniform {
    let fog = linear_rgb(env.fog_color);
    let plain;
    let sky = match sky {
        Some(sky) => sky,
        // Clouds alone: in front of the colour that's there without a sky.
        None => {
            let fog = env.fog_color.to_srgba();
            let fog = [fog.red, fog.green, fog.blue];
            let (top, horizon, ground) = (fog, fog, fog);
            plain = Sky { top, horizon, ground, stars: 0.0, disc_size: 0.0, disc_glow: 0.0, ..Sky::night() };
            &plain
        }
    };
    let size = (sky.disc_size.clamp(0.0, 90.0) / 2.0).to_radians().cos();
    let mut uniform = SkyUniform {
        top: color(sky.top).extend(0.0),
        horizon: color(sky.horizon).extend(0.0),
        ground: color(sky.ground).extend(0.0),
        disc_dir: sky.disc_dir().extend(if sky.disc_size > 0.0 { size } else { 2.0 }),
        disc_color: color(sky.disc_color).extend(sky.disc_glow.clamp(0.0, 1.0)),
        // Only with a Height Fog in the level (shown, even at no strength): without
        // one there's no fog's colour to cover the horizon with.
        haze: fog.extend(if env.fog_enabled { sky.haze.clamp(0.0, 1.0) } else { 0.0 }),
        extra: Vec4::new(
            sky.stars.clamp(0.0, 1.0),
            lightning(time, sky.lightning),
            f32::from(u8::from(sky.texture.is_some())),
            (time * sky.turn_speed / 360.0).fract(),
        ),
        screen: Vec4::new(
            env.color_levels,
            f32::from(u8::from(env.dither)),
            // Without a time of day, the disc is drawn as set, below the horizon too.
            f32::from(u8::from(day.is_some())),
            day.map_or(0.0, |day| 1.0 - day.disc),
        ),
        ..default()
    };
    if let Some(clouds) = clouds {
        uniform.cloud_shape = Vec4::new(
            clouds.height,
            clouds.thickness.max(1.0),
            clouds.cover.clamp(0.0, 1.0),
            clouds.density.max(0.0),
        );
        let [x, z] = clouds.wind;
        uniform.cloud_move = Vec4::new(x, z, clouds.size.max(1.0), clouds.steps.clamp(2, 64) as f32);
        let lit = day.map_or([1.0; 3], |day| day.clouds);
        let lit = |c: [f32; 3]| color([c[0] * lit[0], c[1] * lit[1], c[2] * lit[2]]);
        uniform.cloud_light = lit(clouds.color).extend(0.0);
        uniform.cloud_dark = lit(clouds.dark_color).extend(0.0);
    }
    uniform
}

/// How bright the lightning is now, 0 to 1: at random moments a few quick
/// flashes that fade out.
fn lightning(time: f32, per_minute: f32) -> f32 {
    if per_minute <= 0.0 {
        return 0.0;
    }
    let random = |seed: f32| ((seed * 12.9898).sin() * 43_758.547).rem_euclid(1.0);
    // At most one in each stretch of time.
    let stretch = 60.0 / per_minute;
    let number = (time / stretch).floor();
    let start = random(number) * (stretch - 0.8).max(0.0);
    let since = time - number * stretch - start;
    if !(0.0..0.8).contains(&since) {
        return 0.0;
    }
    let strength = 0.5 + 0.5 * random(number + 0.5);
    let pulses = if (since * 17.0).sin() > -0.3 { 1.0 } else { 0.25 };
    strength * pulses * (1.0 - since / 0.8).powi(2)
}

#[allow(clippy::too_many_arguments)]
fn update_sky(
    mut commands: Commands,
    objects: Query<(&LevelObject, &InheritedVisibility)>,
    (env, day): (EnvironmentNow, Option<Res<DayNow>>),
    time: Res<Time>,
    server: Res<AssetServer>,
    draw: Option<Res<super::draw_mode::DrawMode>>,
    show: Option<Res<super::draw_mode::ShowFlags>>,
    balls: Query<(Entity, &MeshMaterial3d<SkyMaterial>), With<SkyBall>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<SkyMaterial>>,
) {
    let (mut sky, mut clouds) = (None, None);
    for (object, _) in objects.iter().filter(|(_, visible)| visible.get()) {
        match &object.0 {
            ObjectKind::Sky(settings) => sky = sky.or(Some(settings)),
            ObjectKind::Clouds(settings) => clouds = clouds.or(Some(settings)),
            _ => {}
        }
    }
    let ball = balls.single().ok();
    let shown = draw.is_none_or(|d| d.shows_air()) && show.is_none_or(|s| s.sky);
    if (sky.is_none() && clouds.is_none()) || !shown {
        if let Some((ball, _)) = ball {
            commands.entity(ball).despawn();
        }
        return;
    }
    // A sky with a time of day as it is then.
    let day = day.as_ref().and_then(|day| day.0.as_ref()).filter(|_| sky.is_some_and(|sky| sky.time.is_some()));
    let sky = day.map(|day| &day.sky).or(sky);
    let uniform = build_uniform(sky, clouds, &env, day, time.elapsed_secs());
    let texture = sky.and_then(|s| s.texture.clone()).map(|path| server.load(path));
    let Some((_, material)) = ball else {
        commands.spawn((
            SkyBall,
            Effect,
            Mesh3d(meshes.add(Sphere::new(1.0).mesh().ico(4).unwrap_or_else(|_| Sphere::new(1.0).into()))),
            MeshMaterial3d(materials.add(SkyMaterial { uniform, texture })),
            RenderLayers::layer(SKY_LAYER),
            NoFrustumCulling,
        ));
        return;
    };
    // Looking at it mutably sends it to the graphics card again.
    let differs = |m: &SkyMaterial| m.uniform != uniform || m.texture != texture;
    if materials.get(&material.0).is_some_and(differs) {
        if let Some(material) = materials.get_mut(&material.0) {
            (material.uniform, material.texture) = (uniform, texture);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lightning_strikes_now_and_then() {
        let frames = (0..60 * 60).map(|i| lightning(i as f32 / 60.0, 10.0));
        let bright = frames.clone().filter(|b| *b > 0.1).count();
        assert!((60..600).contains(&bright), "{bright}");
        assert!(frames.clone().all(|b| (0.0..=1.0).contains(&b)));
        assert_eq!(lightning(5.0, 0.0), 0.0);
    }

    /// The horizon fades to the Height Fog's colour, there even when it draws no
    /// fog; with none there's nothing to fade to, not black.
    #[test]
    fn the_horizon_fades_to_the_fog_only_with_a_height_fog() {
        let sky = Sky { haze: 0.4, ..Sky::night() };
        let mut env = NosEnvironment { fog_enabled: true, fog_strength: 0.0, fog_color: Color::srgb(0.7, 0.8, 0.88), ..default() };
        let haze = build_uniform(Some(&sky), None, &env, None, 0.0).haze;
        assert_eq!(haze.w, 0.4);
        assert!(haze.truncate().distance(linear_rgb(env.fog_color)) < 1e-6);
        (env.fog_enabled, env.fog_color) = (false, Color::BLACK);
        assert_eq!(build_uniform(Some(&sky), None, &env, None, 0.0).haze.w, 0.0, "no dark band");
    }

    #[test]
    fn the_moon_is_where_it_says() {
        let at = |disc_height, disc_direction| Sky { disc_height, disc_direction, ..default() }.disc_dir();
        assert!(at(0.0, 0.0).distance(Vec3::NEG_Z) < 1e-5);
        assert!(at(90.0, 0.0).distance(Vec3::Y) < 1e-5);
        assert!(at(0.0, 90.0).distance(Vec3::X) < 1e-5);
    }
}
