//! The level's sun, ambient light and fog as objects placed in it: a
//! **Directional Light** ([`NosDirectionalLight`]), an **Ambient Light**
//! ([`NosAmbientLight`]) and a **Height Fog** ([`NosHeightFog`]), as Unreal 5
//! lights a level with an `ADirectionalLight`, an `ASkyLight` and an
//! `AExponentialHeightFog` instead of World Settings. Each has its settings in
//! Properties and is turned or moved with the gizmo: the sun shines along the
//! object's forward direction (−Z), the fog thins out above the object's height.
//!
//! The first of each that's shown (lowest in the level's list) lights the whole
//! level. Each frame, after a level is loaded and before the time of day is worked
//! out ([`super::time_of_day`]), what it says is written into the level's
//! [`NosEnvironment`]: its sun, ambient light and fog, which everything that
//! draws, bakes or lights moving objects reads, per vertex and per pixel alike.
//! Without one there's no sun, no ambient light or no fog (Unreal's level without
//! them is black). Level Settings keeps the rest of the level's settings.
//!
//! Levels saved before these objects had their sun, ambient light and fog in
//! Level Settings: they're made into these objects as the level loads
//! ([`crate::level::EnvironmentData::old_world_light`]).

use bevy::prelude::*;
use serde::{Deserialize, Serialize};

use super::{clamp_fog_glow, time_of_day::work_out_day, LightHidden, LightMobility, NosEnvironment};
use crate::level::{is_one, CurrentLevel, Level, LevelCommandSet, LevelObject, ListOrder, ObjectKind};

pub struct WorldLightPlugin;

impl Plugin for WorldLightPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(PreUpdate, follow_placed_world_light.after(LevelCommandSet).before(work_out_day));
    }
}

/// A Directional Light's settings: the sun or moon, lighting the whole level from
/// one direction, the object's forward (−Z), from far away. Lit per vertex, baked
/// into static objects with their shadows and lighting moving ones; per pixel,
/// in real time with shadows, or from the lightmaps when Baked or Both
/// ([`mobility`](Self::mobility)). Unreal: `ADirectionalLight` (its Intensity,
/// Light Color, Cast Shadows, Volumetric Scattering Intensity, Mobility).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NosDirectionalLight {
    /// sRGB.
    pub color: [f32; 3],
    pub intensity: f32,
    /// Whether things cast shadows in its light: baked per vertex, in real time
    /// per pixel. Unreal: Cast Shadows.
    pub shadows: bool,
    /// How much its light shows in volumetric fog, as a share of what it'd be;
    /// not written at 1. Unreal: Volumetric Scattering Intensity.
    #[serde(skip_serializing_if = "is_one")]
    pub fog_glow: f32,
    /// Lit per pixel: Dynamic shines in real time; Baked is baked into the
    /// lightmaps and light probes by Build > Bake Lighting, after which it has
    /// no real-time light (what moves takes it from the probes and casts no
    /// shadow in it) and game code can't change or turn it; Both is baked onto
    /// what stays and shines in real time on what moves, with its shiny spots
    /// everywhere. A Sky's time of day moves it, so it's lit as Dynamic then
    /// whatever this says. Lit per vertex it's baked into static objects
    /// whatever this says, as before. Not written when Dynamic. Unreal: a
    /// Directional Light's Mobility (Static, Stationary, Movable).
    #[serde(skip_serializing_if = "is_dynamic")]
    pub mobility: LightMobility,
}

fn is_dynamic(mobility: &LightMobility) -> bool {
    *mobility == LightMobility::Dynamic
}

impl Default for NosDirectionalLight {
    /// The engine's own sun: a warm white, a little less than full, live.
    fn default() -> Self {
        Self { color: [1.0, 0.9, 0.75], intensity: 0.9, shadows: true, fog_glow: 1.0, mobility: LightMobility::Dynamic }
    }
}

/// An Ambient Light's settings: the light from all around (the sky's, the
/// room's), the same from every side, so nothing is fully black. Baked into
/// static objects per vertex and lighting moving ones; per pixel, its share of
/// light everywhere, darker in corners with ambient occlusion. Unreal:
/// `ASkyLight` (its Intensity Scale and Light Color, without the sky captured).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NosAmbientLight {
    /// sRGB.
    pub color: [f32; 3],
    pub intensity: f32,
}

impl Default for NosAmbientLight {
    /// A dim, cool light, as the engine's levels always had.
    fn default() -> Self {
        Self { color: [0.45, 0.48, 0.6], intensity: 0.35 }
    }
}

/// A Height Fog's settings: a colour that things fade to with distance, from
/// `start` until they're hidden at `end`, thicker lower down. Its height is the
/// object's: above it the fog thins out by `thinning` a metre, below it it gets
/// thicker. Unreal: `AExponentialHeightFog` (its Fog Inscattering Color, Start
/// Distance, Fog Height Falloff, Fog Max Opacity; its fog is thick by a density
/// where ours fades over a distance, the PS2's way).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NosHeightFog {
    /// sRGB.
    pub color: [f32; 3],
    /// Metres from the eye where things start to fade.
    pub start: f32,
    /// Metres from the eye where they're gone, at its height.
    pub end: f32,
    /// How fast it thins out higher up: 0 the same at every height, 0.2 half as
    /// thick about 3.5 m above its height and twice as thick as far below. Not
    /// written at 0. Unreal: Fog Height Falloff.
    #[serde(skip_serializing_if = "is_none_of_it")]
    pub thinning: f32,
    /// How much of what's far it hides at most, 0 to 1: 1 hides it fully, 0.5
    /// shows it through half. Not written at 1. Unreal: Fog Max Opacity.
    #[serde(skip_serializing_if = "is_one")]
    pub strength: f32,
    /// Its colour is the level's Sky's horizon (at its time of day) instead of
    /// `color`, so far things fade into the sky. Unreal: the fog's colour from
    /// a Sky Atmosphere.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub colour_from_sky: bool,
}

impl Default for NosHeightFog {
    /// A grey-blue fog from 12 m to 55 m, as thick at every height.
    fn default() -> Self {
        Self { color: [0.32, 0.36, 0.45], start: 12.0, end: 55.0, thinning: 0.0, strength: 1.0, colour_from_sky: false }
    }
}

fn is_none_of_it(value: &f32) -> bool {
    *value == 0.0
}

/// The most a Height Fog's `thinning` can be, a metre.
pub const MOST_FOG_THINNING: f32 = 5.0;

/// `thinning` kept from 0 to [`MOST_FOG_THINNING`]; not a number is 0.
pub fn clamp_fog_thinning(thinning: f32) -> f32 {
    if thinning.is_nan() { 0.0 } else { thinning.clamp(0.0, MOST_FOG_THINNING) }
}

/// `strength` kept from 0 to 1; not a number is 1.
pub fn clamp_fog_strength(strength: f32) -> f32 {
    if strength.is_nan() { 1.0 } else { strength.clamp(0.0, 1.0) }
}

/// The world's light that counts: the first shown Directional Light, Ambient
/// Light and Height Fog, with where they are, and the first shown Sky's horizon.
#[derive(Default)]
struct Placed {
    sun: Option<(NosDirectionalLight, Vec3)>,
    ambient: Option<NosAmbientLight>,
    fog: Option<(NosHeightFog, f32)>,
    horizon: Option<[f32; 3]>,
}

impl Placed {
    fn take(&mut self, kind: &ObjectKind, rotation: Quat, height: f32) {
        match kind {
            ObjectKind::DirectionalLight(sun) => drop(self.sun.get_or_insert((*sun, rotation * Vec3::NEG_Z))),
            ObjectKind::AmbientLight(ambient) => drop(self.ambient.get_or_insert(*ambient)),
            ObjectKind::HeightFog(fog) => drop(self.fog.get_or_insert((*fog, height))),
            ObjectKind::Sky(sky) => drop(self.horizon.get_or_insert(sky.horizon)),
            _ => {}
        }
    }

    /// `env` lit by them; `none_left` says which of them had one before and
    /// have none now, so they're taken away (sun, ambient light, fog).
    fn light(&self, env: &mut NosEnvironment, none_left: [bool; 3]) {
        match &self.sun {
            Some((sun, direction)) => {
                env.sun_direction = *direction;
                env.sun_color = Color::srgb_from_array(sun.color);
                env.sun_intensity = sun.intensity.max(0.0);
                env.sun_shadows = sun.shadows;
                env.sun_fog_glow = clamp_fog_glow(sun.fog_glow);
                env.sun_mobility = sun.mobility;
            }
            None if none_left[0] => (env.sun_intensity, env.sun_mobility) = (0.0, LightMobility::Dynamic),
            None => {}
        }
        match &self.ambient {
            Some(ambient) => {
                env.ambient_color = Color::srgb_from_array(ambient.color);
                env.ambient_intensity = ambient.intensity.max(0.0);
            }
            None if none_left[1] => env.ambient_intensity = 0.0,
            None => {}
        }
        match &self.fog {
            Some((fog, height)) => {
                let horizon = self.horizon.filter(|_| fog.colour_from_sky);
                env.fog_enabled = true;
                env.fog_color = Color::srgb_from_array(horizon.unwrap_or(fog.color));
                env.fog_colour_from_sky = horizon.is_some();
                (env.fog_start, env.fog_end) = (fog.start, fog.end);
                env.fog_height = *height;
                env.fog_thinning = clamp_fog_thinning(fog.thinning);
                env.fog_strength = clamp_fog_strength(fog.strength);
            }
            None if none_left[2] => {
                env.fog_enabled = false;
                env.fog_color = Color::BLACK;
                env.fog_colour_from_sky = false;
            }
            None => {}
        }
    }

    fn found(&self) -> [bool; 3] {
        [self.sun.is_some(), self.ambient.is_some(), self.fog.is_some()]
    }
}

/// Which of the sun, ambient light and fog came from an object last frame, and
/// in which level: one that's gone since (deleted, hidden) is taken away. A
/// level made without such objects keeps the light it was given.
#[derive(Default)]
struct HadLast {
    level: Option<u32>,
    found: [bool; 3],
}

/// Writes the first shown Directional Light, Ambient Light and Height Fog into
/// the level's [`NosEnvironment`] (its sun, ambient light and fog), changed only
/// when something did.
#[allow(clippy::type_complexity)]
fn follow_placed_world_light(
    objects: Query<(&LevelObject, &Transform, &GlobalTransform, &Visibility, &InheritedVisibility, Has<ChildOf>, Has<LightHidden>, Option<&ListOrder>)>,
    level: Option<Res<CurrentLevel>>,
    mut env: ResMut<NosEnvironment>,
    mut had: Local<HadLast>,
) {
    let mut shown: Vec<_> = objects
        .iter()
        .filter(|(object, ..)| matches!(object.0, ObjectKind::DirectionalLight(_) | ObjectKind::AmbientLight(_) | ObjectKind::HeightFog(_) | ObjectKind::Sky(_)))
        // Not yet seen by the visibility check the frame it's made: its own
        // switch counts then, unless it's attached to something.
        .filter(|(_, _, _, visibility, inherited, attached, off, _)| !off && *visibility != Visibility::Hidden && (!attached || inherited.get()))
        .collect();
    shown.sort_by_key(|(.., order)| order.copied());
    let mut placed = Placed::default();
    for (object, transform, global, _, _, attached, _, _) in shown {
        // Made this frame, it isn't where it is yet but for its own transform.
        let (rotation, height) = if attached { (global.rotation(), global.translation().y) } else { (transform.rotation, transform.translation.y) };
        placed.take(&object.0, rotation, height);
    }
    let generation = level.map(|level| level.generation);
    let same_level = had.level == generation;
    let none_left = std::array::from_fn(|i| same_level && had.found[i]);
    let mut next = env.clone();
    placed.light(&mut next, none_left);
    env.set_if_neq(next);
    *had = HadLast { level: generation, found: placed.found() };
}

/// The light a level gives as it opens: its Level Settings with its first
/// Directional Light, Ambient Light and Height Fog not hidden in game, as
/// [`follow_placed_world_light`] would make it, in the colour levels and dither
/// its Effect Volumes set to Everywhere give
/// ([`super::post_process_volume::level_colour_levels`]). For tools and tests
/// that look at a level's light without loading it.
pub fn environment_of(level: &Level) -> NosEnvironment {
    let mut env = NosEnvironment::from(&level.environment);
    let mut placed = Placed::default();
    for object in level.objects.iter().filter(|o| !o.hidden_in_game) {
        let at = Transform::from(&object.transform);
        placed.take(&object.kind, at.rotation, at.translation.y);
    }
    placed.light(&mut env, [false; 3]);
    let volumes = level.objects.iter().filter_map(|object| match &object.kind {
        ObjectKind::PostProcessVolume(volume) => Some(volume),
        _ => None,
    });
    if let Some((levels, dither)) = super::post_process_volume::level_colour_levels(volumes) {
        (env.color_levels, env.dither) = (levels, dither);
    }
    env
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        level::{spawn_object, LevelObjectData},
        render::{sky::Sky, time_of_day::TimeOfDayPlugin},
        testing::test_app_with,
    };

    fn app() -> App {
        test_app_with(60.0, (WorldLightPlugin, TimeOfDayPlugin))
    }

    fn sun(intensity: f32, turned: Quat) -> LevelObjectData {
        let light = NosDirectionalLight { intensity, ..default() };
        LevelObjectData::new("Sun", Transform::from_rotation(turned), ObjectKind::DirectionalLight(light))
    }

    #[test]
    fn the_first_shown_sun_ambient_light_and_fog_light_the_level_and_go_with_them() {
        let mut app = app();
        // None placed: the light the level was given stays.
        app.world_mut().resource_mut::<NosEnvironment>().sun_intensity = 0.7;
        app.update();
        assert_eq!(app.world().resource::<NosEnvironment>().sun_intensity, 0.7, "a level made without them keeps its own");

        let down = Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2);
        let first = spawn_object(app.world_mut(), &sun(2.0, down));
        spawn_object(app.world_mut(), &sun(5.0, Quat::IDENTITY));
        let ambient = NosAmbientLight { color: [1.0, 0.0, 0.0], intensity: 0.4 };
        spawn_object(app.world_mut(), &LevelObjectData::new("Ambient", Transform::IDENTITY, ObjectKind::AmbientLight(ambient)));
        let fog = NosHeightFog { start: 3.0, end: 9.0, thinning: 0.5, strength: 0.6, ..default() };
        spawn_object(app.world_mut(), &LevelObjectData::new("Fog", Transform::from_xyz(0.0, -2.0, 0.0), ObjectKind::HeightFog(fog)));
        app.update();
        let env = app.world().resource::<NosEnvironment>().clone();
        assert_eq!(env.sun_intensity, 2.0, "the first one, the very frame it's made");
        assert!(env.sun_direction.distance(Vec3::NEG_Y) < 1e-5, "along its forward: {}", env.sun_direction);
        assert_eq!((env.ambient_intensity, env.ambient_color), (0.4, Color::srgb(1.0, 0.0, 0.0)));
        assert!(env.fog_enabled);
        assert_eq!((env.fog_start, env.fog_end, env.fog_height, env.fog_thinning, env.fog_strength), (3.0, 9.0, -2.0, 0.5, 0.6));

        // Turned with the gizmo: the sun follows.
        app.world_mut().get_mut::<Transform>(first).unwrap().rotation = Quat::from_rotation_x(-0.3);
        app.update();
        let along = Quat::from_rotation_x(-0.3) * Vec3::NEG_Z;
        assert!(app.world().resource::<NosEnvironment>().sun_direction.distance(along) < 1e-5);

        // Hidden: the next one shines; switched off by game code too.
        app.world_mut().entity_mut(first).insert(Visibility::Hidden);
        app.update();
        assert_eq!(app.world().resource::<NosEnvironment>().sun_intensity, 5.0);
        app.world_mut().entity_mut(first).insert(Visibility::Inherited);
        app.world_mut().entity_mut(first).insert(LightHidden);
        app.update();
        assert_eq!(app.world().resource::<NosEnvironment>().sun_intensity, 5.0, "switched off");

        // All gone: no sun, no ambient light, no fog.
        let all: Vec<Entity> = app.world_mut().query_filtered::<Entity, With<LevelObject>>().iter(app.world()).collect();
        for entity in all {
            app.world_mut().despawn(entity);
        }
        app.update();
        let env = app.world().resource::<NosEnvironment>();
        assert_eq!((env.sun_intensity, env.ambient_intensity, env.fog_enabled), (0.0, 0.0, false));
        assert_eq!(env.fog_color, Color::BLACK, "nothing behind the level");
    }

    #[test]
    fn a_fog_can_take_its_colour_from_the_sky() {
        let mut app = app();
        let sky = Sky { horizon: [0.9, 0.2, 0.1], ..Sky::day() };
        spawn_object(app.world_mut(), &LevelObjectData::new("Sky", Transform::IDENTITY, ObjectKind::Sky(sky)));
        let fog = NosHeightFog { color: [0.0, 0.0, 1.0], colour_from_sky: true, ..default() };
        let fog = spawn_object(app.world_mut(), &LevelObjectData::new("Fog", Transform::IDENTITY, ObjectKind::HeightFog(fog)));
        app.update();
        assert_eq!(app.world().resource::<NosEnvironment>().fog_color, Color::srgb(0.9, 0.2, 0.1), "the horizon's");
        app.world_mut().get_mut::<LevelObject>(fog).unwrap().0 = ObjectKind::HeightFog(NosHeightFog { color: [0.0, 0.0, 1.0], ..default() });
        app.update();
        assert_eq!(app.world().resource::<NosEnvironment>().fog_color, Color::srgb(0.0, 0.0, 1.0), "its own");
    }

    #[test]
    fn a_levels_light_is_its_objects() {
        let mut level = Level { name: "Lit".into(), environment: default(), world: default(), game: default(), folders: Vec::new(), objects: vec![sun(3.0, Quat::IDENTITY)] };
        let env = environment_of(&level);
        assert_eq!((env.sun_intensity, env.ambient_intensity, env.fog_enabled), (3.0, 0.0, false));
        level.objects[0].hidden_in_game = true;
        assert_eq!(environment_of(&level).sun_intensity, 0.0, "not in the game");
        assert_eq!((clamp_fog_thinning(f32::NAN), clamp_fog_thinning(9.0), clamp_fog_strength(f32::NAN), clamp_fog_strength(-1.0)), (0.0, MOST_FOG_THINNING, 1.0, 0.0));
    }
}
