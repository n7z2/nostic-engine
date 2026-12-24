//! Lights from game code: a spot light added to any object, and the settings
//! of every light (placed in the level or added) changed while playing, like
//! Unreal's `USpotLightComponent` added to an actor and `ULightComponent`'s
//! setters. A flashlight, a lamp that flickers, a room's lights going out are
//! built from these (rule 13). The level's Directional Light and Ambient Light
//! are lights too: switched, made brighter or another colour the same way, and
//! the Directional Light's shadows and fog glow (Unreal: the same
//! `ULightComponent` setters on a directional or sky light). A Baked light's
//! light (a Baked Directional Light's too) is in the lightmaps, so its setters (but switching it off) and moving it
//! refuse while playing, with a warning, as Unreal's do on a Static light
//! (`light.mobility` says which a light is). Guide:
//! `docs/manual/ActorContext.md`, "light".

use bevy::prelude::*;

use super::{group::LightGroup, StopSet};
use crate::{
    collision::SIGHT_LAYER,
    demo::DemoFlicker,
    render::{
        linear_rgb, Lamp, NosEnvironment,
        LightMobility, clamp_bounce, clamp_bulb_size, clamp_fade_curve, clamp_fog_glow, clamp_shadow_offset, clamp_shadow_offset_on_slopes, clamp_shine, clamp_warmth, LightGroups, LightHidden,
        NosPointLight, NosSpotLight, MOST_TUBE_LENGTH, SHADOW_OFFSET, SHADOW_OFFSET_ON_SLOPES, SPOT_SHADOW_OFFSET, SPOT_SHADOW_OFFSET_ON_SLOPES,
    },
    level::{LevelObject, ObjectKind},
    render::{lighting::SunInLightmaps, time_of_day::DayNow},
    EngineMode,
};

pub(super) fn build(app: &mut App) {
    app.init_resource::<RefusedChanges>()
        .add_systems(OnExit(EngineMode::Playing), (put_lights_back, forget_refused).in_set(StopSet::Cleanup));
}

/// The Baked lights game code was told it can't change or move, and with what:
/// each said once a play ([`refuses_change`]).
#[derive(Resource, Default)]
struct RefusedChanges(bevy::platform::collections::HashSet<(Entity, &'static str)>);

fn forget_refused(mut refused: ResMut<RefusedChanges>) {
    refused.0.clear();
}

/// Whether `of` is a Baked light, which game code can't change or move: its light
/// is baked into the level (per vertex into its static objects' colours, per
/// pixel into lightmaps and light probes), so a change would show nowhere. A
/// Directional Light set to Baked too, unless a Sky's time of day moves it (it's
/// lit as Dynamic then). Says so once a play for each light and function `what`
/// (as Unreal's Static lights' setters, and moving a Static component, do
/// nothing but warn).
pub(super) fn refuses_change(world: &mut World, of: Entity, what: &'static str) -> bool {
    let baked = world.get::<NosPointLight>(of).is_some_and(|light| light.mode == LightMobility::Baked) || sun_mobility(world, of) == Some(LightMobility::Baked);
    if !baked {
        return false;
    }
    let name = world.get::<Name>(of).map_or_else(|| format!("{of}"), |name| name.as_str().to_owned());
    if world.get_resource_or_insert_with(RefusedChanges::default).0.insert((of, what)) {
        warn!(
            "{what} on {name} does nothing: it's a Baked light, its light baked into the level. To change or move it \
             while playing, make its Mobility Dynamic or Both (Properties > Light, or > Directional light)"
        );
    }
    true
}

/// A spot light game code added; taken away when play stops.
#[derive(Component)]
struct SpotLightFromPlay;

/// Lights shown again and added ones taken away, before the level is put back
/// as it was (which puts back the placed lights' settings).
fn put_lights_back(
    mut commands: Commands,
    hidden: Query<Entity, With<LightHidden>>,
    added: Query<Entity, With<SpotLightFromPlay>>,
) {
    for entity in &hidden {
        commands.entity(entity).remove::<LightHidden>();
    }
    for entity in &added {
        commands.entity(entity).remove::<(NosSpotLight, SpotLightFromPlay)>();
    }
}

/// The settings every kind of light has, whichever it is.
enum AnyLight<'a> {
    Point(Mut<'a, NosPointLight>),
    Spot(Mut<'a, NosSpotLight>),
}

/// Whether `of` is a light, placed or added by game code.
pub(super) fn is_light(world: &World, of: Entity) -> bool {
    world.get::<NosSpotLight>(of).is_some() || world.get::<NosPointLight>(of).is_some() || is_world_light(world, of)
}

/// Whether `of` is a Directional Light or an Ambient Light: their settings are
/// in their object's kind ([`crate::render::world_light`]), put back as play
/// stops with the object.
fn is_world_light(world: &World, of: Entity) -> bool {
    world.get::<LevelObject>(of).is_some_and(|o| matches!(o.0, ObjectKind::DirectionalLight(_) | ObjectKind::AmbientLight(_)))
}

/// A Directional Light's Mobility as it's lit: Baked while its light is baked
/// and kept so ([`SunInLightmaps::probes`]: in play it stays so even if game code
/// gives the Sky a time of day, as Unreal's Static light can't be turned);
/// otherwise Dynamic while a Sky's time of day moves it ([`DayNow`]), else its
/// own. `None` if `of` isn't one.
fn sun_mobility(world: &World, of: Entity) -> Option<LightMobility> {
    let ObjectKind::DirectionalLight(sun) = &world.get::<LevelObject>(of)?.0 else { return None };
    let kept = world.get_resource::<SunInLightmaps>().is_some_and(|baked| baked.probes);
    let timed = world.get_resource::<DayNow>().is_some_and(|day| day.0.is_some());
    Some(if kept { LightMobility::Baked } else if timed { LightMobility::Dynamic } else { sun.mobility })
}

/// Warns once a play, for `sky`, that the level's sun is baked and kept so
/// ([`SunInLightmaps::probes`]), so a time of day game code gives the sky won't
/// turn it or its light (the sky's own sun disc, colours and fog follow).
pub(super) fn warn_sun_stays_baked(world: &mut World, sky: Entity) {
    if !world.get_resource::<SunInLightmaps>().is_some_and(|baked| baked.probes) {
        return;
    }
    if world.get_resource_or_insert_with(RefusedChanges::default).0.insert((sky, "sky.set_time_of_day")) {
        warn!(
            "sky.set_time_of_day doesn't turn the sun: it's a Baked light, its light baked into the level. For a sun \
             that moves with the time of day, make its Mobility Dynamic (Properties > Directional light) and bake again"
        );
    }
}

/// Changes a Directional or Ambient Light's settings with `change`, the object
/// marked changed only if they are. False if `of` isn't one.
fn change_world_light(world: &mut World, of: Entity, change: impl FnOnce(&mut ObjectKind)) -> bool {
    if !is_world_light(world, of) {
        return false;
    }
    let mut object = world.get_mut::<LevelObject>(of).expect("a world light");
    let mut kind = object.0.clone();
    change(&mut kind);
    if kind != object.0 {
        object.0 = kind;
    }
    true
}

/// What `read` says of a Directional or Ambient Light; `None` if `of` isn't one.
fn read_world_light<R>(world: &World, of: Entity, read: impl FnOnce(&ObjectKind) -> R) -> Option<R> {
    is_world_light(world, of).then(|| read(&world.get::<LevelObject>(of).expect("a world light").0))
}

/// [`LightGroup::set_visible`], for the engine's own events (`turn_on`,
/// `turn_off`, `toggle`).
pub(super) fn turn_on(world: &mut World, of: Entity, on: bool) -> bool {
    if !is_light(world, of) {
        return false;
    }
    let mut entity = world.entity_mut(of);
    if on {
        entity.remove::<LightHidden>();
    } else {
        entity.insert(LightHidden);
    }
    true
}

/// [`LightGroup::is_visible`].
pub(super) fn is_on(world: &World, of: Entity) -> bool {
    is_light(world, of) && world.get::<LightHidden>(of).is_none()
}

impl LightGroup<'_, '_> {
    /// `of` if it's a Directional Light; an Ambient Light, which shines from
    /// nowhere, isn't.
    fn sun(&self, of: Entity) -> Option<Entity> {
        let object = self.ctx.ecs.get::<LevelObject>(of)?;
        matches!(object.0, ObjectKind::DirectionalLight(_)).then_some(of)
    }

    fn with<R>(self, of: Entity, f: impl FnOnce(AnyLight) -> R) -> Option<R> {
        let mut entity = self.ctx.ecs.get_entity_mut(of).ok()?;
        if entity.contains::<NosSpotLight>() {
            return entity.get_mut::<NosSpotLight>().map(|l| f(AnyLight::Spot(l)));
        }
        entity.get_mut::<NosPointLight>().map(|l| f(AnyLight::Point(l)))
    }

    /// Gives `of` a spot light, drawn per pixel so its edge stays round,
    /// shining along its forward direction (−Z), until play stops: 1.8 bright,
    /// warm white, 14 m, 24° from the middle to the edge until set. Attach `of`
    /// to the player's view (`camera.object`) for a flashlight. Only one spot
    /// light is drawn at a time, the first shown; lamps placed in the level are
    /// lit per vertex and many. False if `of` is gone or already a light.
    /// Unreal: `AActor::AddComponentByClass` with a `USpotLightComponent`.
    pub fn add_spot_light(self, of: Entity) -> bool {
        if is_light(self.ctx.ecs, of) {
            return false;
        }
        let Ok(mut entity) = self.ctx.ecs.get_entity_mut(of) else {
            return false;
        };
        entity.insert((NosSpotLight::default(), SpotLightFromPlay));
        true
    }

    /// Switches a light off (`false`) or on again, keeping its settings, until
    /// play stops: a lamp, a Directional Light (the next shown one, if any,
    /// shines instead) or an Ambient Light. A baked light's light stays in the
    /// walls. False if `of` isn't a light. Unreal: `USceneComponent::SetVisibility`
    /// on the light.
    pub fn set_visible(self, of: Entity, visible: bool) -> bool {
        turn_on(self.ctx.ecs, of, visible)
    }

    /// Whether it gives light; false if it isn't a light. Unreal:
    /// `USceneComponent::IsVisible`.
    pub fn is_visible(self, of: Entity) -> bool {
        is_on(self.ctx.ecs, of)
    }

    /// How bright it is (0 or more), until play stops; a light that flickers
    /// flickers around it. A Directional Light's or Ambient Light's too: the
    /// sun's or the light from all around, on the whole level (lit per vertex,
    /// what's baked into static objects stays). False if `of` isn't a light.
    /// Unreal: `ULightComponent::SetIntensity`, `USkyLightComponent::SetIntensity`.
    pub fn set_intensity(self, of: Entity, intensity: f32) -> bool {
        if refuses_change(self.ctx.ecs, of, "light.set_intensity") {
            return false;
        }
        let intensity = intensity.max(0.0);
        if change_world_light(self.ctx.ecs, of, |kind| match kind {
            ObjectKind::DirectionalLight(l) => l.intensity = intensity,
            ObjectKind::AmbientLight(l) => l.intensity = intensity,
            _ => {}
        }) {
            return true;
        }
        if let Some(mut flicker) = self.ctx.ecs.get_mut::<DemoFlicker>(of) {
            flicker.base_intensity = intensity;
        }
        self.with(of, |light| match light {
            AnyLight::Point(mut l) => l.intensity = intensity,
            AnyLight::Spot(mut l) => l.intensity = intensity,
        })
        .is_some()
    }

    /// 0 if it isn't a light; the steady value of one that flickers. Unreal:
    /// `ULightComponent::Intensity`.
    pub fn intensity(self, of: Entity) -> f32 {
        if let Some(flicker) = self.ctx.ecs.get::<DemoFlicker>(of) {
            return flicker.base_intensity;
        }
        let world = read_world_light(self.ctx.ecs, of, |kind| match kind {
            ObjectKind::DirectionalLight(l) => l.intensity,
            ObjectKind::AmbientLight(l) => l.intensity,
            _ => 0.0,
        });
        if let Some(intensity) = world {
            return intensity;
        }
        self.with(of, |light| match light {
            AnyLight::Point(l) => l.intensity,
            AnyLight::Spot(l) => l.intensity,
        })
        .unwrap_or(0.0)
    }

    /// Its colour (alpha left out), until play stops; a Directional Light's or
    /// Ambient Light's too. False if `of` isn't a light. Unreal:
    /// `ULightComponent::SetLightColor`.
    pub fn set_colour(self, of: Entity, colour: Color) -> bool {
        if refuses_change(self.ctx.ecs, of, "light.set_colour") {
            return false;
        }
        let colour = colour.with_alpha(1.0);
        let srgb = colour.to_srgba();
        let srgb = [srgb.red, srgb.green, srgb.blue];
        if change_world_light(self.ctx.ecs, of, |kind| match kind {
            ObjectKind::DirectionalLight(l) => l.color = srgb,
            ObjectKind::AmbientLight(l) => l.color = srgb,
            _ => {}
        }) {
            return true;
        }
        self.with(of, |light| match light {
            AnyLight::Point(mut l) => l.color = colour,
            AnyLight::Spot(mut l) => l.color = colour,
        })
        .is_some()
    }

    /// Transparent black if it isn't a light. Unreal: `ULightComponent::GetLightColor`.
    pub fn colour(self, of: Entity) -> Color {
        let world = read_world_light(self.ctx.ecs, of, |kind| match kind {
            ObjectKind::DirectionalLight(l) => Color::srgb_from_array(l.color),
            ObjectKind::AmbientLight(l) => Color::srgb_from_array(l.color),
            _ => Color::NONE,
        });
        if let Some(colour) = world {
            return colour;
        }
        self.with(of, |light| match light {
            AnyLight::Point(l) => l.color,
            AnyLight::Spot(l) => l.color,
        })
        .unwrap_or(Color::NONE)
    }

    /// How far it reaches, in metres (at least 0.01), until play stops. False
    /// if `of` isn't a light. Unreal: `ULocalLightComponent::SetAttenuationRadius`.
    pub fn set_range(self, of: Entity, metres: f32) -> bool {
        if refuses_change(self.ctx.ecs, of, "light.set_range") {
            return false;
        }
        let metres = metres.max(0.01);
        self.with(of, |light| match light {
            AnyLight::Point(mut l) => l.range = metres,
            AnyLight::Spot(mut l) => l.range = metres,
        })
        .is_some()
    }

    /// 0 if it isn't a light. Unreal: `ULocalLightComponent::AttenuationRadius`.
    pub fn range(self, of: Entity) -> f32 {
        self.with(of, |light| match light {
            AnyLight::Point(l) => l.range,
            AnyLight::Spot(l) => l.range,
        })
        .unwrap_or(0.0)
    }

    /// A spot light's cone: degrees from its middle to its edge (0 to 89, NaN
    /// as 0; the edge is soft), until play stops. False if `of` isn't a spot light (an
    /// added one, or a Spot Light placed in the level). Unreal:
    /// `USpotLightComponent::SetOuterConeAngle`.
    pub fn set_cone_angle(self, of: Entity, degrees: f32) -> bool {
        if refuses_change(self.ctx.ecs, of, "light.set_cone_angle") {
            return false;
        }
        // NaN counts as 0, as below 0 does.
        let degrees = if degrees.is_nan() { 0.0 } else { degrees.clamp(0.0, 89.0) };
        self.with(of, |light| match light {
            AnyLight::Point(mut l) if l.angle.is_some() => {
                l.angle = Some(degrees);
                true
            }
            AnyLight::Point(_) => false,
            AnyLight::Spot(mut l) => {
                l.angle = degrees;
                true
            }
        })
        .unwrap_or(false)
    }

    /// 0 if it isn't a spot light. Unreal: `USpotLightComponent::OuterConeAngle`.
    pub fn cone_angle(self, of: Entity) -> f32 {
        self.with(of, |light| match light {
            AnyLight::Point(l) => l.angle.unwrap_or(0.0),
            AnyLight::Spot(l) => l.angle,
        })
        .unwrap_or(0.0)
    }

    /// Whether things cast shadows in its light, until play stops. Every light
    /// does unless set otherwise (a placed light: its Shadows in Properties).
    /// Lit per pixel they're drawn in real time, as the project's Shadow
    /// Quality says (a tube light's from its middle); lit per vertex, a baked light's
    /// shadows stay in the walls as they were baked and dynamic lights cast
    /// none; a Baked light baked into the level's lightmaps casts none in real
    /// time either (what moves casts no shadow in it). A Directional Light's too (lit per vertex, moving objects follow);
    /// not an Ambient Light's, which has none. False if `of` isn't a light that
    /// can cast them. Unreal: `ULightComponent::SetCastShadows`.
    pub fn set_cast_shadows(self, of: Entity, on: bool) -> bool {
        if refuses_change(self.ctx.ecs, of, "light.set_cast_shadows") {
            return false;
        }
        if let Some(sun) = self.sun(of) {
            return change_world_light(self.ctx.ecs, sun, |kind| {
                if let ObjectKind::DirectionalLight(l) = kind {
                    l.shadows = on;
                }
            });
        }
        self.with(of, |light| match light {
            AnyLight::Point(mut l) => l.shadows = on,
            AnyLight::Spot(mut l) => l.shadows = on,
        })
        .is_some()
    }

    /// False if it isn't a light. Unreal: `ULightComponent::CastShadows`.
    pub fn casts_shadows(self, of: Entity) -> bool {
        if let Some(shadows) = read_world_light(self.ctx.ecs, of, |kind| matches!(kind, ObjectKind::DirectionalLight(l) if l.shadows)) {
            return shadows;
        }
        self.with(of, |light| match light {
            AnyLight::Point(l) => l.shadows,
            AnyLight::Spot(l) => l.shadows,
        })
        .unwrap_or(false)
    }

    /// How much its light shows in volumetric fog, as a share of what it'd be (0
    /// for none, 1 as it is, at most 100), until play stops: a stronger shaft or
    /// glow without lighting the room more. Counts when lit per pixel, where
    /// there is such fog, but not for a Baked light baked into the level's
    /// lightmaps: its light in fog comes from their light probes, as it was
    /// baked. A Directional Light's too: stronger shafts through a
    /// window without lighting the level more. False if `of` isn't a light
    /// shining from somewhere (an Ambient Light isn't). Unreal:
    /// `ULightComponent::SetVolumetricScatteringIntensity`.
    pub fn set_fog_glow(self, of: Entity, share: f32) -> bool {
        if refuses_change(self.ctx.ecs, of, "light.set_fog_glow") {
            return false;
        }
        let share = clamp_fog_glow(share);
        if let Some(sun) = self.sun(of) {
            return change_world_light(self.ctx.ecs, sun, |kind| {
                if let ObjectKind::DirectionalLight(l) = kind {
                    l.fog_glow = share;
                }
            });
        }
        self.with(of, |light| match light {
            AnyLight::Point(mut l) => l.fog_glow = share,
            AnyLight::Spot(mut l) => l.fog_glow = share,
        })
        .is_some()
    }

    /// 0 if it isn't a light. Unreal:
    /// `ULightComponent::VolumetricScatteringIntensity`.
    pub fn fog_glow(self, of: Entity) -> f32 {
        if let Some(share) = read_world_light(self.ctx.ecs, of, |kind| if let ObjectKind::DirectionalLight(l) = kind { l.fog_glow } else { 0.0 }) {
            return share;
        }
        self.with(of, |light| match light {
            AnyLight::Point(l) => l.fog_glow,
            AnyLight::Spot(l) => l.fog_glow,
        })
        .unwrap_or(0.0)
    }

    /// Whether its light fades evenly to its range, until play stops, instead of
    /// as a real lamp's, which is very bright close by: a flashlight held near a
    /// wall, a lamp right beside one. Counts when lit per pixel; lit per vertex
    /// every light fades so. False if `of` isn't a light. Unreal:
    /// `UPointLightComponent::SetUseInverseSquaredFalloff`, turned off.
    pub fn set_fades_evenly(self, of: Entity, on: bool) -> bool {
        if refuses_change(self.ctx.ecs, of, "light.set_fades_evenly") {
            return false;
        }
        self.with(of, |light| match light {
            AnyLight::Point(mut l) => l.fades_evenly = on,
            AnyLight::Spot(mut l) => l.fades_evenly = on,
        })
        .is_some()
    }

    /// False if it isn't a light, or fades as a real lamp's. Unreal:
    /// `UPointLightComponent::bUseInverseSquaredFalloff`, turned off.
    pub fn fades_evenly(self, of: Entity) -> bool {
        self.with(of, |light| match light {
            AnyLight::Point(l) => l.fades_evenly,
            AnyLight::Spot(l) => l.fades_evenly,
        })
        .unwrap_or(false)
    }

    /// How fast its light dies off towards its reach where it fades evenly: lit
    /// per vertex always, per pixel with `set_fades_evenly`. 0.5 (bright nearly
    /// up to its reach) to 16 (gone soon after it leaves the light), 2 for every
    /// light until set (NaN as 2), until play stops. A baked light's light stays
    /// in the walls as baked. False if `of` isn't a light. Unreal:
    /// `UPointLightComponent::SetLightFalloffExponent`.
    pub fn set_fade_curve(self, of: Entity, curve: f32) -> bool {
        if refuses_change(self.ctx.ecs, of, "light.set_fade_curve") {
            return false;
        }
        let curve = clamp_fade_curve(curve);
        self.with(of, |light| match light {
            AnyLight::Point(mut l) => l.fade_curve = curve,
            AnyLight::Spot(mut l) => l.fade_curve = curve,
        })
        .is_some()
    }

    /// 2 unless set; 0 if it isn't a light. Unreal:
    /// `UPointLightComponent::LightFalloffExponent`.
    pub fn fade_curve(self, of: Entity) -> f32 {
        self.with(of, |light| match light {
            AnyLight::Point(l) => l.fade_curve,
            AnyLight::Spot(l) => l.fade_curve,
        })
        .unwrap_or(0.0)
    }

    /// How strong its shiny spots are, lit per pixel (per vertex there are none):
    /// 0 for none, 1 as a real light's, at most 2 (NaN as 1), until play stops.
    /// False if `of` isn't a light. Unreal: `ULightComponent::SetSpecularScale`.
    pub fn set_shine(self, of: Entity, share: f32) -> bool {
        if refuses_change(self.ctx.ecs, of, "light.set_shine") {
            return false;
        }
        let share = clamp_shine(share);
        self.with(of, |light| match light {
            AnyLight::Point(mut l) => l.shine = share,
            AnyLight::Spot(mut l) => l.shine = share,
        })
        .is_some()
    }

    /// 1 unless set; 0 if it isn't a light. Unreal:
    /// `ULightComponent::SpecularScale`.
    pub fn shine(self, of: Entity) -> f32 {
        self.with(of, |light| match light {
            AnyLight::Point(l) => l.shine,
            AnyLight::Spot(l) => l.shine,
        })
        .unwrap_or(0.0)
    }

    /// How much of a placed light's light comes back from what it lights: 0 for
    /// none, 1 as a real light's, at most 6 (NaN as 1), until play stops. While
    /// playing it shows per pixel, on a point light's; a baked light's stays in
    /// the walls as baked. False if `of` isn't a placed light: one from
    /// `add_spot_light` has no bounce. Unreal:
    /// `ULightComponent::SetIndirectLightingIntensity`.
    pub fn set_bounce(self, of: Entity, share: f32) -> bool {
        if refuses_change(self.ctx.ecs, of, "light.set_bounce") {
            return false;
        }
        let share = clamp_bounce(share);
        self.with(of, |light| match light {
            AnyLight::Point(mut l) => {
                l.bounce = share;
                true
            }
            AnyLight::Spot(_) => false,
        })
        .unwrap_or(false)
    }

    /// 1 unless set; 0 if it isn't a placed light. Unreal:
    /// `ULightComponent::IndirectLightingIntensity`.
    pub fn bounce(self, of: Entity) -> f32 {
        self.with(of, |light| match light {
            AnyLight::Point(l) => l.bounce,
            AnyLight::Spot(_) => 0.0,
        })
        .unwrap_or(0.0)
    }

    /// How big what shines is, lit per pixel: metres across, 0 (a point) to 2 (NaN
    /// as 0), until play stops. The bigger, the softer its shadows' edges, the
    /// more so the further from what casts them, and the wider its shiny spots; a
    /// tube is as thick. With the project's Shadow Quality Low edges stay hard.
    /// Soft edges take the graphics card longer. False if `of` isn't a light.
    /// Unreal: `UPointLightComponent::SetSourceRadius`, half of it.
    pub fn set_bulb_size(self, of: Entity, metres: f32) -> bool {
        if refuses_change(self.ctx.ecs, of, "light.set_bulb_size") {
            return false;
        }
        let metres = clamp_bulb_size(metres);
        self.with(of, |light| match light {
            AnyLight::Point(mut l) => l.bulb_size = metres,
            AnyLight::Spot(mut l) => l.bulb_size = metres,
        })
        .is_some()
    }

    /// 0 unless set, or if it isn't a light. Unreal:
    /// `UPointLightComponent::SourceRadius`, half of it.
    pub fn bulb_size(self, of: Entity) -> f32 {
        self.with(of, |light| match light {
            AnyLight::Point(l) => l.bulb_size,
            AnyLight::Spot(l) => l.bulb_size,
        })
        .unwrap_or(0.0)
    }

    /// Where its shadows are looked up, lit per pixel: metres towards the light, 0
    /// to 0.5 (NaN as its kind's usual), until play stops. More against speckles
    /// on lit surfaces, less where shadows don't touch what casts them. False if
    /// `of` isn't a light. Unreal: `ULightComponent::SetShadowBias`.
    pub fn set_shadow_offset(self, of: Entity, metres: f32) -> bool {
        if refuses_change(self.ctx.ecs, of, "light.set_shadow_offset") {
            return false;
        }
        self.with(of, |light| match light {
            AnyLight::Point(mut l) => {
                let usual = if l.angle.is_some() { SPOT_SHADOW_OFFSET } else { SHADOW_OFFSET };
                l.shadow_offset = clamp_shadow_offset(metres, usual);
            }
            AnyLight::Spot(mut l) => l.shadow_offset = clamp_shadow_offset(metres, SPOT_SHADOW_OFFSET),
        })
        .is_some()
    }

    /// Unless set, 0.04 for a point or tube light and 0.02 for a spot light; 0 if
    /// it isn't a light. Unreal: `ULightComponent::ShadowBias`.
    pub fn shadow_offset(self, of: Entity) -> f32 {
        self.with(of, |light| match light {
            AnyLight::Point(l) => l.shadow_offset,
            AnyLight::Spot(l) => l.shadow_offset,
        })
        .unwrap_or(0.0)
    }

    /// As `set_shadow_offset`, off the surface the way it faces, in pixels of the
    /// shadow map, 0 to 10: against stripes where its light only grazes a surface.
    /// False if `of` isn't a light. Unreal: `ULightComponent::SetShadowSlopeBias`.
    pub fn set_shadow_offset_on_slopes(self, of: Entity, pixels: f32) -> bool {
        if refuses_change(self.ctx.ecs, of, "light.set_shadow_offset_on_slopes") {
            return false;
        }
        self.with(of, |light| match light {
            AnyLight::Point(mut l) => {
                let usual = if l.angle.is_some() { SPOT_SHADOW_OFFSET_ON_SLOPES } else { SHADOW_OFFSET_ON_SLOPES };
                l.shadow_offset_on_slopes = clamp_shadow_offset_on_slopes(pixels, usual);
            }
            AnyLight::Spot(mut l) => l.shadow_offset_on_slopes = clamp_shadow_offset_on_slopes(pixels, SPOT_SHADOW_OFFSET_ON_SLOPES),
        })
        .is_some()
    }

    /// Unless set, 1 for a point or tube light and 1.8 for a spot light; 0 if it
    /// isn't a light. Unreal: `ULightComponent::ShadowSlopeBias`.
    pub fn shadow_offset_on_slopes(self, of: Entity) -> f32 {
        self.with(of, |light| match light {
            AnyLight::Point(l) => l.shadow_offset_on_slopes,
            AnyLight::Spot(l) => l.shadow_offset_on_slopes,
        })
        .unwrap_or(0.0)
    }

    /// Whether its shadows cut its light in volumetric fog, until play stops (lit
    /// per pixel, where there is such fog and it casts shadows). Off, its light
    /// there goes through things, which saves time where nobody sees it. False if
    /// `of` isn't a light. Unreal: `ULightComponentBase::SetCastVolumetricShadow`.
    pub fn set_shadows_in_fog(self, of: Entity, on: bool) -> bool {
        if refuses_change(self.ctx.ecs, of, "light.set_shadows_in_fog") {
            return false;
        }
        self.with(of, |light| match light {
            AnyLight::Point(mut l) => l.shadows_in_fog = on,
            AnyLight::Spot(mut l) => l.shadows_in_fog = on,
        })
        .is_some()
    }

    /// On unless set; false if it isn't a light. Unreal:
    /// `ULightComponentBase::bCastVolumetricShadow`.
    pub fn shadows_in_fog(self, of: Entity) -> bool {
        self.with(of, |light| match light {
            AnyLight::Point(l) => l.shadows_in_fog,
            AnyLight::Spot(l) => l.shadows_in_fog,
        })
        .unwrap_or(false)
    }

    /// Its Warmth in kelvin, 1000 (deep orange) to 15000 (blue; NaN as 6500,
    /// white), until play stops: a candle about 1900, an old bulb 2700, a tube
    /// 4000, moonlight about 8000. Its light takes that colour (times its own)
    /// once `set_colour_from_warmth` is on. A baked light's light stays in the
    /// walls as baked. False if `of` isn't a light. Unreal:
    /// `ULightComponent::SetTemperature`.
    pub fn set_warmth(self, of: Entity, kelvin: f32) -> bool {
        if refuses_change(self.ctx.ecs, of, "light.set_warmth") {
            return false;
        }
        let kelvin = clamp_warmth(kelvin);
        self.with(of, |light| match light {
            AnyLight::Point(mut l) => l.warmth = kelvin,
            AnyLight::Spot(mut l) => l.warmth = kelvin,
        })
        .is_some()
    }

    /// 6500 (white) unless set; 0 if it isn't a light. Unreal:
    /// `ULightComponent::Temperature`.
    pub fn warmth(self, of: Entity) -> f32 {
        self.with(of, |light| match light {
            AnyLight::Point(l) => l.warmth,
            AnyLight::Spot(l) => l.warmth,
        })
        .unwrap_or(0.0)
    }

    /// Whether it shines its colour times its Warmth's colour (`true`) or its
    /// colour alone, until play stops; both lighting methods. False if `of`
    /// isn't a light. Unreal: `ULightComponent::SetUseTemperature`.
    pub fn set_colour_from_warmth(self, of: Entity, on: bool) -> bool {
        if refuses_change(self.ctx.ecs, of, "light.set_colour_from_warmth") {
            return false;
        }
        self.with(of, |light| match light {
            AnyLight::Point(mut l) => l.colour_from_warmth = on,
            AnyLight::Spot(mut l) => l.colour_from_warmth = on,
        })
        .is_some()
    }

    /// False if it isn't a light, or shines its colour alone. Unreal:
    /// `ULightComponent::bUseTemperature`.
    pub fn colour_from_warmth(self, of: Entity) -> bool {
        self.with(of, |light| match light {
            AnyLight::Point(l) => l.colour_from_warmth,
            AnyLight::Spot(l) => l.colour_from_warmth,
        })
        .unwrap_or(false)
    }

    /// The Light groups it's in, 1, 2 and 3, until play stops: it lights only
    /// objects that share one with it (`rendering.set_light_groups`), in both
    /// lighting methods, and in none lights nothing. Every light and object is
    /// in group 1 alone until set. An object in other groups still stops its
    /// light, leaving a shadow (`rendering.set_cast_shadows`), and volumetric
    /// fog shows it whatever its groups. A baked light's light stays in the
    /// walls as baked. False if `of` isn't a light. Unreal:
    /// `ULightComponent::SetLightingChannels`.
    pub fn set_groups(self, of: Entity, one: bool, two: bool, three: bool) -> bool {
        if refuses_change(self.ctx.ecs, of, "light.set_groups") {
            return false;
        }
        let groups = LightGroups::new(one, two, three);
        self.with(of, |light| match light {
            AnyLight::Point(mut l) => l.groups = groups,
            AnyLight::Spot(mut l) => l.groups = groups,
        })
        .is_some()
    }

    /// Whether it's in this Light group, 1 to 3 (false for any other number);
    /// only in 1 unless set; false if it isn't a light. Unreal:
    /// `ULightComponent::LightingChannels`.
    pub fn in_group(self, of: Entity, group: i32) -> bool {
        self.with(of, |light| match light {
            AnyLight::Point(l) => l.groups.has(group),
            AnyLight::Spot(l) => l.groups.has(group),
        })
        .unwrap_or(false)
    }

    /// A point light's tube: metres along its object's X axis (0 is a bulb, at
    /// most [`MOST_TUBE_LENGTH`], NaN as 0), for light bars and neon tubes,
    /// until play stops. A baked light's light stays in the walls as baked. False
    /// if `of` isn't a point light (a spot light has none). Unreal:
    /// `UPointLightComponent::SetSourceLength`.
    pub fn set_tube_length(self, of: Entity, metres: f32) -> bool {
        if refuses_change(self.ctx.ecs, of, "light.set_tube_length") {
            return false;
        }
        let metres = if metres.is_nan() { 0.0 } else { metres.clamp(0.0, MOST_TUBE_LENGTH) };
        self.with(of, |light| match light {
            AnyLight::Point(mut l) if l.angle.is_none() => {
                l.length = metres;
                true
            }
            AnyLight::Point(_) | AnyLight::Spot(_) => false,
        })
        .unwrap_or(false)
    }

    /// 0 if it isn't a point light, or is a bulb. Unreal:
    /// `UPointLightComponent::SourceLength`.
    pub fn tube_length(self, of: Entity) -> f32 {
        self.with(of, |light| match light {
            AnyLight::Point(l) => l.length,
            AnyLight::Spot(_) => 0.0,
        })
        .unwrap_or(0.0)
    }

    /// Its Mobility (Properties > Light, or > Directional light), which game code
    /// can't change: Baked (only baked, so it can't be changed or moved while
    /// playing: its setters and moving it do nothing but warn once), Both (baked,
    /// and live on what moves) or Dynamic (live only). A Directional Light's as
    /// it's lit: Dynamic while a Sky's time of day moves it, but Baked while its
    /// baked light is kept (a time of day given in play doesn't turn it). Dynamic for a spot
    /// light game code added, the level's Ambient Light, and anything that isn't
    /// a light. Unreal: `USceneComponent::Mobility` (`GetMobility`).
    pub fn mobility(self, of: Entity) -> LightMobility {
        if let Some(sun) = sun_mobility(self.ctx.ecs, of) {
            return sun;
        }
        self.ctx.ecs.get::<NosPointLight>(of).map_or(LightMobility::Dynamic, |light| light.mode)
    }

    /// How much light reaches `at` now, 0 in the dark: the level's lamps and spot
    /// lights that are on (each with Cast Shadows stopped by what blocks Sight on
    /// the way, characters left out), its Directional Light (stopped the same way
    /// if it casts shadows) and its Ambient Light, added up as their brightness
    /// (a white lamp of Intensity 1 right at it gives about 1; Baked lights count,
    /// as do Light groups and a flicker as it is now). Light bounced off walls
    /// isn't in it. Lit per vertex and per pixel alike. For a game's own measure
    /// of being seen, as perception's Needs Light, or a stealth game's light gem.
    /// Unreal has none (a light gem is game code there); Unity:
    /// `LightProbes.GetInterpolatedProbe`.
    pub fn brightness_at(self, at: Vec3) -> f32 {
        brightness_at(self.ctx.ecs, at)
    }
}

/// Metres before a lamp that don't stop its light: its own shade or fitting.
const NEAR_THE_LAMP: f32 = 0.15;

/// [`LightGroup::brightness_at`].
pub(super) fn brightness_at(world: &mut World, at: Vec3) -> f32 {
    if !at.is_finite() {
        return 0.0;
    }
    let mut characters = world.query_filtered::<Entity, With<crate::character::Character>>();
    let characters: Vec<Entity> = characters.iter(world).collect();
    let mut lamps = world.query_filtered::<(Entity, AnyOf<(&NosPointLight, &NosSpotLight)>, Option<&InheritedVisibility>), Without<LightHidden>>();
    let lamps: Vec<(Entity, Lamp)> = lamps
        .iter(world)
        .filter(|(.., shown)| shown.is_none_or(|shown| shown.get()))
        .map(|(e, (point, spot), _)| {
            let place = GlobalTransform::from(super::world_transform(world, e));
            let lamp = match (point, spot) {
                (Some(point), _) => Lamp::new(point, &place),
                (None, Some(spot)) => Lamp::of_spot(spot, &place),
                (None, None) => unreachable!("AnyOf has one"),
            };
            (e, lamp)
        })
        .collect();
    let environment = match world.get_resource::<DayNow>().and_then(|day| day.0.as_ref()) {
        Some(day) => day.environment.clone(),
        None => world.get_resource::<NosEnvironment>().cloned().unwrap_or_default(),
    };
    let blocked = |from: Vec3, to: Vec3, also: Option<Entity>| {
        let way = to - from;
        let reach = way.length() - NEAR_THE_LAMP;
        let mut left_out = characters.clone();
        left_out.extend(also);
        reach > 0.0 && super::cast(world, from, way, reach, &left_out, SIGHT_LAYER).is_some()
    };
    let mut light = linear_rgb(environment.ambient_color) * environment.ambient_intensity.max(0.0);
    if environment.sun_intensity > 0.0 {
        let to_sun = (-environment.sun_direction).try_normalize().unwrap_or(Vec3::Y);
        if !(environment.sun_shadows && blocked(at, at + to_sun * SUN_FAR, None)) {
            light += linear_rgb(environment.sun_color) * environment.sun_intensity;
        }
    }
    for (entity, lamp) in lamps {
        let own = super::looking::root_of(world, entity);
        // A few places along a tube, as moving objects are lit by one.
        let along: &[f32] = if lamp.axis == Vec3::ZERO { &[0.0] } else { &[-0.8, -0.4, 0.0, 0.4, 0.8] };
        for part in along {
            let from = lamp.position + lamp.axis * *part;
            let reaching = lamp.reaching(at - from) / along.len() as f32;
            if reaching != Vec3::ZERO && !(lamp.shadows && blocked(at, from, Some(own))) {
                light += reaching;
            }
        }
    }
    light.max(Vec3::ZERO).dot(Vec3::new(0.3, 0.6, 0.1))
}

/// How far towards the sun something may stop its light.
const SUN_FAR: f32 = 500.0;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        actor::ActorContext,
        level::{spawn_object, LevelObjectData, ObjectKind},
        render::{LightMobility, WHITE_WARMTH},
        testing::{run, stop, test_app},
    };

    fn spot_query(app: &mut App) -> Vec<Entity> {
        let mut query = app.world_mut().query_filtered::<Entity, With<NosSpotLight>>();
        query.iter(app.world()).collect()
    }

    /// The level's sun and ambient light answer the light functions that fit
    /// them, and are as placed again when play stops.
    #[test]
    fn the_sun_and_the_ambient_light_are_lights_until_play_stops() {
        use crate::render::world_light::{NosAmbientLight, NosDirectionalLight};
        let mut app = test_app(60.0);
        let sun = spawn_object(app.world_mut(), &LevelObjectData::new("Sun", Transform::IDENTITY, ObjectKind::DirectionalLight(NosDirectionalLight::default())));
        let ambient = spawn_object(app.world_mut(), &LevelObjectData::new("Sky", Transform::IDENTITY, ObjectKind::AmbientLight(NosAmbientLight::default())));
        run(&mut app, 0.1);
        let mut ctx = ActorContext { ecs: app.world_mut(), entity: sun };
        assert!(ctx.light().is_visible(sun) && ctx.light().is_visible(ambient));
        assert_eq!((ctx.light().intensity(sun), ctx.light().intensity(ambient)), (0.9, 0.35));
        assert!(ctx.light().set_intensity(sun, 4.0) && ctx.light().set_intensity(ambient, -1.0));
        assert_eq!((ctx.light().intensity(sun), ctx.light().intensity(ambient)), (4.0, 0.0));
        assert!(ctx.light().set_colour(ambient, Color::srgba(0.0, 0.5, 1.0, 0.2)));
        assert_eq!(ctx.light().colour(ambient), Color::srgb(0.0, 0.5, 1.0));
        assert!(ctx.light().casts_shadows(sun) && !ctx.light().casts_shadows(ambient));
        assert!(ctx.light().set_cast_shadows(sun, false) && !ctx.light().casts_shadows(sun));
        assert!(!ctx.light().set_cast_shadows(ambient, true), "it has no shadows");
        assert!(ctx.light().set_fog_glow(sun, 500.0) && !ctx.light().set_fog_glow(ambient, 2.0));
        assert_eq!((ctx.light().fog_glow(sun), ctx.light().fog_glow(ambient)), (100.0, 0.0));
        assert!(!ctx.light().set_range(sun, 5.0) && ctx.light().range(sun) == 0.0, "nothing a lamp has alone");
        assert!(!ctx.light().add_spot_light(sun), "it's a light already");
        assert!(ctx.light().set_visible(sun, false) && !ctx.light().is_visible(sun));
        let ObjectKind::DirectionalLight(now) = &app.world().get::<LevelObject>(sun).unwrap().0 else { panic!() };
        assert_eq!((now.intensity, now.shadows, now.fog_glow), (4.0, false, 100.0), "in its object, which the level's light follows");

        stop(&mut app);
        let ObjectKind::DirectionalLight(back) = &app.world().get::<LevelObject>(sun).unwrap().0 else { panic!() };
        assert_eq!(*back, NosDirectionalLight::default(), "as placed");
        let ObjectKind::AmbientLight(back) = &app.world().get::<LevelObject>(ambient).unwrap().0 else { panic!() };
        assert_eq!(*back, NosAmbientLight::default());
        assert!(app.world().get::<LightHidden>(sun).is_none(), "shown again");
    }

    #[test]
    fn spot_lights_are_added_set_and_taken_away_on_stop() {
        let mut app = test_app(60.0);
        let torch = spawn_object(app.world_mut(), &LevelObjectData::new("Torch", Transform::IDENTITY, ObjectKind::Empty));
        run(&mut app, 0.1);
        let mut ctx = ActorContext { ecs: app.world_mut(), entity: torch };
        assert!(!ctx.light().is_visible(torch), "not a light yet");
        assert!(!ctx.light().set_intensity(torch, 2.0));
        assert!(ctx.light().add_spot_light(torch));
        assert!(!ctx.light().add_spot_light(torch), "it has one");
        assert!(ctx.light().is_visible(torch));
        assert_eq!(ctx.light().intensity(torch), 1.8);
        assert_eq!(ctx.light().range(torch), 14.0);
        assert_eq!(ctx.light().cone_angle(torch), 24.0);

        assert!(ctx.light().set_intensity(torch, 3.0));
        assert!(ctx.light().set_colour(torch, Color::srgba(1.0, 0.5, 0.25, 0.1)));
        assert!(ctx.light().set_range(torch, 6.0));
        assert!(ctx.light().set_cone_angle(torch, 120.0));
        assert_eq!(ctx.light().intensity(torch), 3.0);
        assert_eq!(ctx.light().colour(torch), Color::srgba(1.0, 0.5, 0.25, 1.0));
        assert_eq!(ctx.light().range(torch), 6.0);
        assert_eq!(ctx.light().cone_angle(torch), 89.0, "within a half turn");
        ctx.light().set_cone_angle(torch, f32::NAN);
        assert_eq!(ctx.light().cone_angle(torch), 0.0, "NaN as 0");
        ctx.light().set_intensity(torch, -1.0);
        ctx.light().set_range(torch, 0.0);
        assert_eq!((ctx.light().intensity(torch), ctx.light().range(torch)), (0.0, 0.01));

        assert!(ctx.light().set_visible(torch, false));
        assert!(!ctx.light().is_visible(torch));
        assert!(ctx.components().get::<LightHidden>(torch).is_some(), "left out when drawing");
        assert!(ctx.light().set_visible(torch, true));
        assert!(ctx.light().is_visible(torch));
        ctx.light().set_visible(torch, false);

        assert!(ctx.light().casts_shadows(torch), "on, as every light");
        assert!(ctx.light().set_cast_shadows(torch, false));
        assert!(!ctx.light().casts_shadows(torch));
        assert_eq!(ctx.light().fog_glow(torch), 1.0, "in fog as it is");
        for (set, kept) in [(2.5, 2.5), (-1.0, 0.0), (f32::NAN, 0.0), (f32::INFINITY, 100.0)] {
            assert!(ctx.light().set_fog_glow(torch, set));
            assert_eq!(ctx.light().fog_glow(torch), kept, "{set}");
        }
        assert!(!ctx.components().get::<NosSpotLight>(torch).unwrap().shadows);
        assert!(!ctx.light().fades_evenly(torch), "as a real lamp unless told");
        assert!(ctx.light().set_fades_evenly(torch, true) && ctx.light().fades_evenly(torch));
        assert_eq!(ctx.light().warmth(torch), 6500.0, "white unless set");
        assert!(!ctx.light().colour_from_warmth(torch), "its own colour unless told");
        for (set, kept) in [(2700.0, 2700.0), (100.0, 1000.0), (f32::INFINITY, 15000.0), (f32::NAN, 6500.0)] {
            assert!(ctx.light().set_warmth(torch, set));
            assert_eq!(ctx.light().warmth(torch), kept, "{set}");
        }
        assert_eq!((ctx.light().fade_curve(torch), ctx.light().shine(torch)), (2.0, 1.0), "as every light");
        for (set, curve, shine) in [(1.5, 1.5, 1.5), (0.0, 0.5, 0.0), (f32::INFINITY, 16.0, 2.0), (f32::NAN, 2.0, 1.0)] {
            assert!(ctx.light().set_fade_curve(torch, set) && ctx.light().set_shine(torch, set));
            assert_eq!((ctx.light().fade_curve(torch), ctx.light().shine(torch)), (curve, shine), "{set}");
        }
        assert!(!ctx.light().set_bounce(torch, 1.0) && ctx.light().bounce(torch) == 0.0, "never baked, and none per pixel");
        assert_eq!((ctx.light().bulb_size(torch), ctx.light().shadows_in_fog(torch)), (0.0, true), "as every light");
        let offsets = |ctx: &mut ActorContext| (ctx.light().shadow_offset(torch), ctx.light().shadow_offset_on_slopes(torch));
        assert_eq!(offsets(&mut ctx), (0.02, 1.8), "as every spot light");
        for (set, bulb, kept) in [(0.25, 0.25, (0.25, 0.25)), (-1.0, 0.0, (0.0, 0.0)), (f32::INFINITY, 2.0, (0.5, 10.0)), (f32::NAN, 0.0, (0.02, 1.8))] {
            assert!(ctx.light().set_bulb_size(torch, set) && ctx.light().set_shadow_offset(torch, set) && ctx.light().set_shadow_offset_on_slopes(torch, set));
            assert_eq!((ctx.light().bulb_size(torch), offsets(&mut ctx)), (bulb, kept), "{set}");
        }
        assert!(ctx.light().set_shadows_in_fog(torch, false) && !ctx.light().shadows_in_fog(torch));
        let groups = |ctx: &mut ActorContext| [1, 2, 3].map(|group| ctx.light().in_group(torch, group));
        assert_eq!(groups(&mut ctx), [true, false, false], "as every light");
        assert!(ctx.light().set_groups(torch, false, true, true));
        assert_eq!(groups(&mut ctx), [false, true, true]);
        assert!(!ctx.light().in_group(torch, 0) && !ctx.light().in_group(torch, 4) && !ctx.light().in_group(torch, -1), "no such group");
        ctx.light().set_warmth(torch, 1900.0);
        assert!(ctx.light().set_colour_from_warmth(torch, true) && ctx.light().colour_from_warmth(torch));
        let spot = ctx.components().get::<NosSpotLight>(torch).unwrap();
        let shining = spot.shining_colour().to_linear();
        assert!(shining.red > shining.green && shining.blue < 0.01, "a candle's orange: {shining:?}");
        assert!(!ctx.light().set_tube_length(torch, 1.0) && ctx.light().tube_length(torch) == 0.0, "a spot has no tube");

        stop(&mut app);
        assert!(spot_query(&mut app).is_empty(), "taken away on Stop");
        assert!(app.world().get::<LightHidden>(torch).is_none());
    }

    #[test]
    fn a_baked_light_refuses_to_change_or_move_and_says_so_once() {
        let mut app = test_app(60.0);
        let kind = |mode| ObjectKind::PointLight { color: [1.0; 3], intensity: 1.0, range: 5.0, mode, length: 0.0, shadows: true, fog_glow: 1.0, fades_evenly: false, fade_curve: crate::render::FADE_CURVE, shine: 1.0, bounce: 1.0, bulb_size: 0.0, shadow_offset: crate::render::SHADOW_OFFSET, shadow_offset_on_slopes: crate::render::SHADOW_OFFSET_ON_SLOPES, shadows_in_fog: true, warmth: WHITE_WARMTH, colour_from_warmth: false, groups: Default::default() };
        let baked = spawn_object(app.world_mut(), &LevelObjectData::new("Baked Lamp", Transform::from_xyz(0.0, 2.0, 0.0), kind(LightMobility::Baked)));
        let both = spawn_object(app.world_mut(), &LevelObjectData::new("Both Lamp", Transform::from_xyz(1.0, 2.0, 0.0), kind(LightMobility::Both)));
        let crate_ = spawn_object(app.world_mut(), &LevelObjectData::new("Crate", Transform::IDENTITY, ObjectKind::Empty));
        run(&mut app, 0.1);
        let mut ctx = ActorContext { ecs: app.world_mut(), entity: crate_ };
        assert_eq!((ctx.light().mobility(baked), ctx.light().mobility(both), ctx.light().mobility(crate_)), (LightMobility::Baked, LightMobility::Both, LightMobility::Dynamic));
        // Every setter: false, and the light as it was.
        assert!(!ctx.light().set_intensity(baked, 5.0) && ctx.light().intensity(baked) == 1.0);
        let colour = ctx.light().colour(baked);
        assert!(!ctx.light().set_colour(baked, Color::srgb(1.0, 0.0, 0.0)) && ctx.light().colour(baked) == colour);
        assert!(!ctx.light().set_range(baked, 1.0) && ctx.light().range(baked) == 5.0);
        assert!(!ctx.light().set_cast_shadows(baked, false) && ctx.light().casts_shadows(baked));
        assert!(!ctx.light().set_bounce(baked, 2.0) && !ctx.light().set_tube_length(baked, 1.0) && !ctx.light().set_groups(baked, false, true, false));
        assert!(!ctx.light().set_fades_evenly(baked, true) && !ctx.light().set_warmth(baked, 2000.0) && !ctx.light().set_bulb_size(baked, 0.5));
        // Switching it off still works (its baked light stays, as before).
        assert!(ctx.light().set_visible(baked, false));
        // It can't be moved, attached or teleported; put where it is, nothing changes.
        let here = ctx.transform().get_of(baked).unwrap();
        assert!(!ctx.transform().set_of(baked, here.with_translation(Vec3::new(3.0, 2.0, 0.0))));
        assert!(ctx.transform().set_of(baked, here), "where it is: nothing to refuse");
        assert!(!ctx.transform().teleport(baked, Transform::from_xyz(5.0, 0.0, 0.0), false));
        assert!(!ctx.transform().attach_to(baked, crate_, "", Transform::IDENTITY, crate::actor::AttachRules::SNAP));
        ctx.transform().attach(baked, crate_, Transform::IDENTITY);
        assert_eq!(ctx.transform().get_of(baked), Some(here));
        // A Both light can be changed (its baked light stays as baked).
        assert!(ctx.light().set_intensity(both, 2.0) && ctx.light().intensity(both) == 2.0);
        assert!(ctx.transform().set_of(both, Transform::from_xyz(1.0, 3.0, 0.0)));
        // Said once a light and function, until play stops.
        let refused = app.world().resource::<RefusedChanges>();
        assert!(refused.0.contains(&(baked, "light.set_intensity")) && refused.0.contains(&(baked, "transform.set_of")));
        assert!(refused.0.contains(&(baked, "transform.attach")), "named as called");
        assert_eq!(refused.0.len(), 14);
        stop(&mut app);
        assert!(app.world().resource::<RefusedChanges>().0.is_empty());
    }

    /// A sun baked and kept so stays Baked in play, a time of day given to the
    /// sky or not: its setters refuse, and the sky's time of day says once that
    /// it won't turn it.
    #[test]
    fn a_baked_sun_stays_baked_when_play_gives_the_sky_a_time_of_day() {
        use crate::render::{sky::Sky, time_of_day::day_at, world_light::NosDirectionalLight, NosEnvironment};
        let mut app = test_app(60.0);
        let placed = NosDirectionalLight { mobility: LightMobility::Baked, ..default() };
        let sun = spawn_object(app.world_mut(), &LevelObjectData::new("Sun", Transform::IDENTITY, ObjectKind::DirectionalLight(placed)));
        let sky = spawn_object(app.world_mut(), &LevelObjectData::new("Sky", Transform::IDENTITY, ObjectKind::Sky(default())));
        let crate_ = spawn_object(app.world_mut(), &LevelObjectData::new("Crate", Transform::IDENTITY, ObjectKind::Empty));
        run(&mut app, 0.1);
        app.insert_resource(SunInLightmaps { lightmaps: true, probes: true, version: 1 });
        app.insert_resource(DayNow(Some(day_at(9.0, &Sky::default(), &NosEnvironment::default()))));
        let mut ctx = ActorContext { ecs: app.world_mut(), entity: crate_ };
        assert_eq!(ctx.light().mobility(sun), LightMobility::Baked, "kept baked, the time of day or not");
        assert!(!ctx.light().set_intensity(sun, 3.0) && ctx.light().intensity(sun) == 0.9);
        assert!(ctx.sky().set_time_of_day(15.0), "the sky's own time still set");
        assert!(app.world().resource::<RefusedChanges>().0.contains(&(sky, "sky.set_time_of_day")), "said once");
        // Not kept baked: a time of day makes it Dynamic.
        app.insert_resource(SunInLightmaps::default());
        let mut ctx = ActorContext { ecs: app.world_mut(), entity: crate_ };
        assert_eq!(ctx.light().mobility(sun), LightMobility::Dynamic);
        assert!(ctx.light().set_intensity(sun, 3.0));
    }

    #[test]
    fn placed_lights_are_set_and_put_back_on_stop() {
        let mut app = test_app(60.0);
        let (warmth, colour_from_warmth) = (2700.0, true);
        let point = ObjectKind::PointLight { color: [1.0; 3], intensity: 1.0, range: 5.0, mode: LightMobility::Dynamic, length: 1.5, shadows: false, fog_glow: 3.0, fades_evenly: true, fade_curve: crate::render::FADE_CURVE, shine: 1.0, bounce: 1.0, bulb_size: 0.0, shadow_offset: crate::render::SHADOW_OFFSET, shadow_offset_on_slopes: crate::render::SHADOW_OFFSET_ON_SLOPES, shadows_in_fog: true, warmth, colour_from_warmth, groups: Default::default() };
        let (warmth, colour_from_warmth) = (WHITE_WARMTH, false);
        let spot = ObjectKind::SpotLight { color: [1.0; 3], intensity: 1.0, range: 5.0, angle: 30.0, mode: LightMobility::Dynamic, shadows: false, fog_glow: 1.0, fades_evenly: false, fade_curve: crate::render::FADE_CURVE, shine: 1.0, bounce: 1.0, bulb_size: 0.0, shadow_offset: crate::render::SPOT_SHADOW_OFFSET, shadow_offset_on_slopes: crate::render::SPOT_SHADOW_OFFSET_ON_SLOPES, shadows_in_fog: true, warmth, colour_from_warmth, groups: Default::default() };
        let lamp = LevelObjectData { flicker: true, ..LevelObjectData::new("Lamp", Transform::IDENTITY, point) };
        let lamp = spawn_object(app.world_mut(), &lamp);
        let spot = spawn_object(app.world_mut(), &LevelObjectData::new("Spot", Transform::IDENTITY, spot));
        run(&mut app, 0.1);
        let mut ctx = ActorContext { ecs: app.world_mut(), entity: lamp };
        assert!(!ctx.light().add_spot_light(lamp), "already a light");
        assert!(ctx.light().set_intensity(lamp, 0.5));
        assert!(ctx.light().set_colour(lamp, Color::srgb(1.0, 0.0, 0.0)));
        assert!(!ctx.light().set_cone_angle(lamp, 10.0), "a point light has no cone");
        assert_eq!(ctx.light().cone_angle(lamp), 0.0);
        assert!(ctx.light().set_cone_angle(spot, 10.0));
        assert_eq!(ctx.light().cone_angle(spot), 10.0);
        assert!(ctx.light().set_visible(lamp, false));
        assert!(!ctx.light().is_visible(lamp));
        assert_eq!(ctx.components().get::<DemoFlicker>(lamp).unwrap().base_intensity, 0.5, "flickers around it");
        assert_eq!(ctx.light().intensity(lamp), 0.5);
        assert!(!ctx.light().casts_shadows(spot), "as placed");
        assert!(ctx.light().set_cast_shadows(lamp, true) && ctx.light().set_cast_shadows(spot, true));
        assert!(ctx.light().casts_shadows(lamp) && ctx.light().casts_shadows(spot));
        let nothing = Entity::from_raw(9999);
        assert_eq!(ctx.light().fog_glow(lamp), 3.0, "as placed");
        assert!(ctx.light().set_fog_glow(spot, 0.5));
        assert_eq!(ctx.light().fog_glow(spot), 0.5);
        assert!(ctx.light().fades_evenly(lamp), "as placed");
        assert!(ctx.light().set_fades_evenly(lamp, false) && !ctx.light().fades_evenly(lamp));
        assert!(!ctx.light().set_fades_evenly(nothing, true) && !ctx.light().fades_evenly(nothing), "not a light");
        assert!(!ctx.light().set_fog_glow(nothing, 1.0) && ctx.light().fog_glow(nothing) == 0.0, "not a light");
        assert!(!ctx.light().set_cast_shadows(nothing, true) && !ctx.light().casts_shadows(nothing), "not a light");
        assert_eq!(ctx.light().warmth(lamp), 2700.0, "as placed");
        assert!(ctx.light().colour_from_warmth(lamp), "as placed");
        assert!(ctx.light().set_warmth(spot, 8000.0) && ctx.light().set_colour_from_warmth(spot, true));
        assert_eq!((ctx.light().warmth(spot), ctx.light().colour_from_warmth(spot)), (8000.0, true));
        assert!(!ctx.light().set_warmth(nothing, 2000.0) && ctx.light().warmth(nothing) == 0.0, "not a light");
        assert!(!ctx.light().set_colour_from_warmth(nothing, true) && !ctx.light().colour_from_warmth(nothing), "not a light");
        assert_eq!((ctx.light().fade_curve(lamp), ctx.light().shine(lamp), ctx.light().bounce(lamp)), (2.0, 1.0, 1.0), "as placed");
        for light in [lamp, spot] {
            assert!(ctx.light().set_fade_curve(light, 8.0) && ctx.light().set_shine(light, 0.0) && ctx.light().set_bounce(light, 3.0));
            assert_eq!((ctx.light().fade_curve(light), ctx.light().shine(light), ctx.light().bounce(light)), (8.0, 0.0, 3.0));
        }
        for (set, kept) in [(-1.0, 0.0), (f32::INFINITY, 6.0), (f32::NAN, 1.0)] {
            assert!(ctx.light().set_bounce(lamp, set) && ctx.light().bounce(lamp) == kept, "{set}");
        }
        for (light, usual) in [(lamp, (0.04, 1.0)), (spot, (0.02, 1.8))] {
            let offsets = |ctx: &mut ActorContext| (ctx.light().shadow_offset(light), ctx.light().shadow_offset_on_slopes(light));
            assert_eq!((ctx.light().bulb_size(light), offsets(&mut ctx), ctx.light().shadows_in_fog(light)), (0.0, usual, true), "as placed");
            assert!(ctx.light().set_shadow_offset(light, f32::NAN) && ctx.light().set_shadow_offset_on_slopes(light, f32::NAN));
            assert_eq!(offsets(&mut ctx), usual, "its kind's");
            assert!(ctx.light().set_bulb_size(light, 0.3) && ctx.light().set_shadows_in_fog(light, false));
            assert!(ctx.light().set_shadow_offset(light, 0.1) && ctx.light().set_shadow_offset_on_slopes(light, 3.0));
            assert_eq!((ctx.light().bulb_size(light), offsets(&mut ctx), ctx.light().shadows_in_fog(light)), (0.3, (0.1, 3.0), false));
        }
        for light in [lamp, spot] {
            assert!(ctx.light().in_group(light, 1) && !ctx.light().in_group(light, 2), "as placed");
            assert!(ctx.light().set_groups(light, false, false, false));
            assert!([1, 2, 3].into_iter().all(|group| !ctx.light().in_group(light, group)), "in none");
            assert!(ctx.light().set_groups(light, false, true, false) && ctx.light().in_group(light, 2));
        }
        assert!(!ctx.light().set_groups(nothing, true, true, true) && !ctx.light().in_group(nothing, 1), "not a light");
        assert!(!ctx.light().set_bulb_size(nothing, 1.0) && ctx.light().bulb_size(nothing) == 0.0, "not a light");
        assert!(!ctx.light().set_shadow_offset(nothing, 0.1) && ctx.light().shadow_offset(nothing) == 0.0, "not a light");
        assert!(!ctx.light().set_shadow_offset_on_slopes(nothing, 1.0) && ctx.light().shadow_offset_on_slopes(nothing) == 0.0, "not a light");
        assert!(!ctx.light().set_shadows_in_fog(nothing, true) && !ctx.light().shadows_in_fog(nothing), "not a light");
        assert!(!ctx.light().set_fade_curve(nothing, 1.0) && ctx.light().fade_curve(nothing) == 0.0, "not a light");
        assert!(!ctx.light().set_shine(nothing, 1.0) && ctx.light().shine(nothing) == 0.0, "not a light");
        assert!(!ctx.light().set_bounce(nothing, 1.0) && ctx.light().bounce(nothing) == 0.0, "not a light");
        assert_eq!(ctx.light().tube_length(lamp), 1.5, "as placed");
        for (set, kept) in [(3.0, 3.0), (-1.0, 0.0), (f32::NAN, 0.0), (f32::INFINITY, MOST_TUBE_LENGTH)] {
            assert!(ctx.light().set_tube_length(lamp, set));
            assert_eq!(ctx.light().tube_length(lamp), kept, "{set}");
        }
        ctx.light().set_tube_length(lamp, 3.0);
        assert!(!ctx.light().set_tube_length(spot, 1.0) && ctx.light().tube_length(spot) == 0.0, "a placed spot has no tube");
        assert!(!ctx.light().set_tube_length(nothing, 1.0) && ctx.light().tube_length(nothing) == 0.0, "not a light");

        stop(&mut app);
        let light = app.world().get::<NosPointLight>(lamp).unwrap();
        assert_eq!((light.intensity, light.color), (1.0, Color::srgb(1.0, 1.0, 1.0)), "as placed again");
        assert!(!light.shadows, "its Shadows as placed");
        assert_eq!((light.warmth, light.colour_from_warmth, light.length), (2700.0, true, 1.5), "its Warmth and tube as placed");
        assert_eq!((light.fade_curve, light.shine, light.bounce), (2.0, 1.0, 1.0), "how it fades and shines as placed");
        let shadowed = (light.bulb_size, light.shadow_offset, light.shadow_offset_on_slopes, light.shadows_in_fog);
        assert_eq!(shadowed, (0.0, SHADOW_OFFSET, SHADOW_OFFSET_ON_SLOPES, true), "and its shadows");
        assert_eq!(light.groups, LightGroups::default(), "and what it lights");
        let spot_light = app.world().get::<NosPointLight>(spot).unwrap();
        assert_eq!((spot_light.warmth, spot_light.colour_from_warmth), (WHITE_WARMTH, false));
        assert_eq!(app.world().get::<NosPointLight>(spot).unwrap().angle, Some(30.0));
        assert!(app.world().get::<LightHidden>(lamp).is_none());
    }
}
