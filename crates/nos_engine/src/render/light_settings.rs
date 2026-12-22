//! What a light can be told that Bevy's lights can't: its **Fade curve** (how it
//! dies off towards its Reach), its **Shine** (its shiny spots), its **Bounce**
//! (how much of its light comes back from what it lights), its **Bulb size**
//! (how soft its shadows' edges are) and its **Light groups** (which objects it
//! lights, [`super::light_groups`]). Unreal: Light Falloff Exponent, Specular
//! Scale, Indirect Lighting Intensity, Source Radius and Lighting Channels.
//!
//! Lit per vertex, [`Lamp`](super::Lamp) has the curve, the bounce and the groups.
//! Lit per pixel, the lights are Bevy's and have no place for any of these, but
//! what they're sent to the graphics card as (`GpuClusterableObject`) has two
//! numbers left over, always 0: [`write_light_looks`] writes these settings
//! there, after Bevy has sent its lights, for the lights that have any set. So 0
//! means "as every light". Read by `light_looks`, `lights_object` and
//! `bounced_from` in `nos_vertex_lit.wgsl` and by `volumetric_fog.wgsl`.
//!
//! The Bulb size goes where Bevy keeps the size for its own soft shadows, which
//! are left switched off (`experimental_pbr_pcss`): they take a size in no unit
//! (a bulb of 10 cm does nothing) and are grainy without temporal anti-aliasing.
//! Ours (`soft_shadows.wgsl`) are told by a size below 0, which Bevy's shadows
//! take as none: so in volumetric fog, which uses those, shadows don't soften with
//! it. Bevy's lights have a place for the other settings of a light's shadows
//! ([`NosPointLight::shadow_offset`] and on slopes). The first moves its shadows
//! in fog too; the second does nothing there, as fog faces no way.
//!
//! The second number also says whether the light is Baked or Both
//! ([`NosPointLight::mode`]): a surface with a lightmap ([`crate::lightmap`])
//! leaves out a Baked light, and a Both light's diffuse light, which are in it.
//!
//! This leans on Bevy 0.16's insides: how those numbers lie in memory, and that
//! nothing else uses them. Recheck when Bevy is upgraded (a test draws each).

use std::collections::HashMap;

use bevy::{
    asset::{load_internal_asset, weak_handle},
    pbr::{GlobalClusterableObjectMeta, GpuClusterableObject, GpuClusterableObjects},
    prelude::*,
    render::{
        render_resource::ShaderType, renderer::RenderQueue, sync_world::RenderEntity, Extract, ExtractSchedule, Render, RenderApp,
        RenderSet,
    },
};

use super::{lighting::TubeLightPart, LightGroups, LightMobility, NosPointLight, NosSpotLight};

/// The Fade curve every light has until set: (1 - distance / Reach)².
pub const FADE_CURVE: f32 = 2.0;
/// The lowest Fade curve: bright nearly up to its Reach.
pub const LEAST_FADE_CURVE: f32 = 0.5;
/// The highest Fade curve: gone soon after it leaves the light.
pub const MOST_FADE_CURVE: f32 = 16.0;
/// The most a light's Shine can be: twice a real light's.
pub const MOST_SHINE: f32 = 2.0;
/// The most a light's Bounce can be.
pub const MOST_BOUNCE: f32 = 6.0;
/// The biggest a light's bulb can be, in metres across.
pub const MOST_BULB_SIZE: f32 = 2.0;
/// Where a point or tube light's shadows are looked up until set, in metres
/// towards it: half of Bevy's own 0.08, which let light through anything thinner
/// than 8 cm along its way (stripes of light beside a cupboard door).
pub const SHADOW_OFFSET: f32 = 0.04;
/// As [`SHADOW_OFFSET`], how far off the surface, in shadow map pixels from corner
/// to corner (as Bevy counts them: 1.4 of their sides): more than Bevy's 0.6, to
/// make up for it.
pub const SHADOW_OFFSET_ON_SLOPES: f32 = 1.0;
/// As [`SHADOW_OFFSET`], for a spot light: Bevy's own.
pub const SPOT_SHADOW_OFFSET: f32 = SpotLight::DEFAULT_SHADOW_DEPTH_BIAS;
/// As [`SHADOW_OFFSET_ON_SLOPES`], for a spot light: Bevy's own.
pub const SPOT_SHADOW_OFFSET_ON_SLOPES: f32 = SpotLight::DEFAULT_SHADOW_NORMAL_BIAS;
/// The most a light's Shadow offset can be, in metres.
pub const MOST_SHADOW_OFFSET: f32 = 0.5;
/// The most a light's Shadow offset on slopes can be, in shadow map pixels from
/// corner to corner.
pub const MOST_SHADOW_OFFSET_ON_SLOPES: f32 = 10.0;

/// What a light's Bounce, sent to the per-pixel shader less 1, has added for a
/// Baked light (twice for a Both): `baked_kind` in `nos_vertex_lit.wgsl` takes it out.
const BAKED_STEP: f32 = 16.0;

const SOFT_SHADOWS: Handle<Shader> = weak_handle!("7c1f4e0a-93d5-4b7e-a2c8-5de09b36f411");

/// A setting kept between `least` and `most`; something that isn't a number is
/// `usual`.
fn kept_in(value: f32, least: f32, most: f32, usual: f32) -> f32 {
    if value.is_nan() {
        usual
    } else {
        value.clamp(least, most)
    }
}

pub(crate) fn clamp_fade_curve(curve: f32) -> f32 {
    kept_in(curve, LEAST_FADE_CURVE, MOST_FADE_CURVE, FADE_CURVE)
}

pub(crate) fn clamp_shine(share: f32) -> f32 {
    kept_in(share, 0.0, MOST_SHINE, 1.0)
}

pub(crate) fn clamp_bounce(share: f32) -> f32 {
    kept_in(share, 0.0, MOST_BOUNCE, 1.0)
}

pub(crate) fn clamp_bulb_size(metres: f32) -> f32 {
    kept_in(metres, 0.0, MOST_BULB_SIZE, 0.0)
}

/// `usual`: the kind of light's ([`SHADOW_OFFSET`], [`SPOT_SHADOW_OFFSET`]).
pub(crate) fn clamp_shadow_offset(metres: f32, usual: f32) -> f32 {
    kept_in(metres, 0.0, MOST_SHADOW_OFFSET, usual)
}

/// `usual`: the kind of light's ([`SHADOW_OFFSET_ON_SLOPES`],
/// [`SPOT_SHADOW_OFFSET_ON_SLOPES`]).
pub(crate) fn clamp_shadow_offset_on_slopes(pixels: f32, usual: f32) -> f32 {
    kept_in(pixels, 0.0, MOST_SHADOW_OFFSET_ON_SLOPES, usual)
}

/// `light` with `left` of the way to its Reach to go (1 at the light, 0 at its
/// Reach), faded along its Fade `curve`. As `faded` in `nos_vertex_lit.wgsl`.
pub(crate) fn faded(light: Vec3, left: f32, curve: f32) -> Vec3 {
    if curve == FADE_CURVE {
        light * left * left // to the last bit as before there were curves
    } else {
        light * left.powf(curve)
    }
}

/// How a light's settings differ from every light's, as the per-pixel shaders
/// are given them.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct LightLooks {
    /// The Fade curve less [`FADE_CURVE`], 0 for a light that doesn't fade evenly.
    curve: f32,
    /// Shine less 1.
    shine: f32,
    /// Bounce less 1. A placed spot light's is sent too, but the shader doesn't
    /// read it: only a point light's shows per pixel. Always 0 for a
    /// [`NosSpotLight`], which has none.
    bounce: f32,
    /// The Bulb size, metres across.
    bulb: f32,
    groups: LightGroups,
    /// In lightmaps: 0 not (Dynamic), 1 Baked, 2 Both.
    baked: u8,
}

impl LightLooks {
    fn new(fades_evenly: bool, curve: f32, shine: f32, bounce: f32, bulb: f32, groups: LightGroups) -> Self {
        let curve = if fades_evenly { clamp_fade_curve(curve) - FADE_CURVE } else { 0.0 };
        Self { curve, shine: clamp_shine(shine) - 1.0, bounce: clamp_bounce(bounce) - 1.0, bulb: clamp_bulb_size(bulb), groups, baked: 0 }
    }

    fn of_point(light: &NosPointLight) -> Self {
        let baked = match light.mode {
            LightMobility::Dynamic => 0,
            LightMobility::Baked => 1,
            LightMobility::Both => 2,
        };
        Self { baked, ..Self::new(light.fades_evenly, light.fade_curve, light.shine, light.bounce, light.bulb_size, light.groups) }
    }

    fn of_spot(light: &NosSpotLight) -> Self {
        Self::new(light.fades_evenly, light.fade_curve, light.shine, 1.0, light.bulb_size, light.groups)
    }

    /// In Bevy's two numbers left over: the curve (as a share of its most, in the
    /// lower half as WGSL's `pack2x16snorm`), the shine (13 bits above it) and the
    /// Light groups (the top three, what differs from every light's) in the first,
    /// the bounce in the second, [`BAKED_STEP`] more for a Baked light and twice
    /// that for a Both (the bounce, less 1, is from -1 to 5, so they're told
    /// apart). All 0 for every light's.
    fn packed(self) -> [u8; 8] {
        let whole = |share: f32, most: f32| (share.clamp(-1.0, 1.0) * most).round() as i32 as u32;
        let curve = whole(self.curve / (MOST_FADE_CURVE - FADE_CURVE), 32767.0) & 0xffff;
        let shine = whole(self.shine, 4095.0) & 0x1fff;
        let first = curve | shine << 16 | self.groups.other_than_usual() << 29;
        let mut bytes = [0; 8];
        bytes[..4].copy_from_slice(&first.to_le_bytes());
        bytes[4..].copy_from_slice(&(self.bounce + BAKED_STEP * f32::from(self.baked)).to_le_bytes());
        bytes
    }

    /// Where Bevy keeps the size for its own soft shadows: how far the bulb
    /// reaches from its middle, below 0 (the module's description says why).
    /// Bevy's 0 for none.
    fn packed_bulb(self) -> [u8; 4] {
        (0.0 - self.bulb / 2.0).to_le_bytes()
    }
}

/// Every light whose settings aren't every light's, in the render world.
#[derive(Resource, Default)]
struct ChangedLooks(HashMap<Entity, LightLooks>);

pub(super) struct LightSettingsPlugin;

impl Plugin for LightSettingsPlugin {
    fn build(&self, app: &mut App) {
        load_internal_asset!(app, SOFT_SHADOWS, "soft_shadows.wgsl", Shader::from_wgsl);
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else { return };
        render_app
            .init_resource::<ChangedLooks>()
            .add_systems(ExtractSchedule, extract_light_looks)
            // After Bevy has sent its lights (`prepare_lights`, in ManageViews).
            .add_systems(Render, write_light_looks.in_set(RenderSet::PrepareResources));
    }
}

/// Which of Bevy's lights have settings of their own: a light's, or for a part
/// of a tube light its tube's.
#[allow(clippy::type_complexity)]
fn extract_light_looks(
    mut looks: ResMut<ChangedLooks>,
    lights: Extract<
        Query<
            (RenderEntity, Option<&NosPointLight>, Option<&NosSpotLight>, Option<&TubeLightPart>),
            Or<(With<PointLight>, With<SpotLight>)>,
        >,
    >,
    tubes: Extract<Query<&NosPointLight>>,
) {
    looks.0.clear();
    for (entity, point, spot, part) in &lights {
        let tube = part.and_then(|part| tubes.get(part.light).ok());
        let look = point.or(tube).map(LightLooks::of_point).or(spot.map(LightLooks::of_spot)).unwrap_or_default();
        if look != default() {
            looks.0.insert(entity, look);
        }
    }
}

/// Where in what Bevy sends for each light the two numbers left over are: its
/// last eight bytes (`texture_index`, unused for lights, and `pad`).
fn left_over(index: usize) -> u64 {
    let size = GpuClusterableObject::min_size().get();
    (index as u64 + 1) * size - 8
}

/// Where in it the size for Bevy's soft shadows is (`soft_shadow_size`): before
/// `shadow_map_near_z` and the two left over.
fn soft_shadow_size(index: usize) -> u64 {
    left_over(index) - 8
}

fn write_light_looks(looks: Res<ChangedLooks>, lights: Res<GlobalClusterableObjectMeta>, queue: Res<RenderQueue>) {
    if looks.0.is_empty() {
        return;
    }
    let buffer = match &lights.gpu_clusterable_objects {
        GpuClusterableObjects::Storage(buffer) => buffer.buffer(),
        GpuClusterableObjects::Uniform(buffer) => buffer.buffer(),
    };
    let Some(buffer) = buffer else { return };
    for (entity, look) in &looks.0 {
        let Some(place) = lights.entity_to_index.get(entity).map(|index| left_over(*index)) else { continue };
        if place + 8 <= buffer.size() {
            queue.write_buffer(buffer, place, &look.packed());
            if look.bulb > 0.0 {
                queue.write_buffer(buffer, soft_shadow_size(lights.entity_to_index[entity]), &look.packed_bulb());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_are_kept_in_range() {
        assert_eq!([0.0, 1.0, 2.0, 99.0, f32::NAN].map(clamp_fade_curve), [LEAST_FADE_CURVE, 1.0, 2.0, MOST_FADE_CURVE, FADE_CURVE]);
        assert_eq!([-1.0, 0.0, 0.4, f32::INFINITY, f32::NAN].map(clamp_shine), [0.0, 0.0, 0.4, MOST_SHINE, 1.0]);
        assert_eq!([-1.0, 0.0, 3.0, f32::INFINITY, f32::NAN].map(clamp_bounce), [0.0, 0.0, 3.0, MOST_BOUNCE, 1.0]);
        assert_eq!([-1.0, 0.1, f32::INFINITY, f32::NAN].map(clamp_bulb_size), [0.0, 0.1, MOST_BULB_SIZE, 0.0]);
        let offset = |metres: f32| clamp_shadow_offset(metres, SPOT_SHADOW_OFFSET);
        assert_eq!([-1.0, 0.1, f32::INFINITY, f32::NAN].map(offset), [0.0, 0.1, MOST_SHADOW_OFFSET, SPOT_SHADOW_OFFSET]);
        let slopes = |pixels: f32| clamp_shadow_offset_on_slopes(pixels, SHADOW_OFFSET_ON_SLOPES);
        assert_eq!([-1.0, 3.0, f32::INFINITY, f32::NAN].map(slopes), [0.0, 3.0, MOST_SHADOW_OFFSET_ON_SLOPES, SHADOW_OFFSET_ON_SLOPES]);
    }

    #[test]
    fn a_higher_curve_is_gone_sooner_and_all_end_at_the_reach() {
        let at = |left: f32, curve: f32| faded(Vec3::ONE, left, curve).x;
        for curve in [LEAST_FADE_CURVE, 1.0, FADE_CURVE, 8.0, MOST_FADE_CURVE] {
            assert_eq!((at(1.0, curve), at(0.0, curve)), (1.0, 0.0), "{curve}");
        }
        assert!(at(0.5, 1.0) > at(0.5, FADE_CURVE) && at(0.5, FADE_CURVE) > at(0.5, 8.0));
        assert_eq!(at(0.3, FADE_CURVE), 1.0 * 0.3 * 0.3);
        assert!((at(0.3, 2.000_01) - at(0.3, FADE_CURVE)).abs() < 1e-5, "no step beside the usual curve");
    }

    /// 0 is what Bevy has there, so nothing's written for every other light.
    #[test]
    fn a_light_as_every_light_is_packed_as_nothing() {
        assert_eq!(LightLooks::of_point(&default()), default());
        assert_eq!(LightLooks::of_spot(&default()), default());
        assert_eq!(LightLooks::default().packed(), [0; 8]);
        // A curve does nothing to a light that fades as a real lamp's.
        let curved = NosPointLight { fade_curve: 8.0, ..default() };
        assert_eq!(LightLooks::of_point(&curved), default());
        let even = LightLooks::of_point(&NosPointLight { fades_evenly: true, shine: 0.0, bounce: 0.0, ..curved });
        assert_eq!(even, LightLooks { curve: 6.0, shine: -1.0, bounce: -1.0, ..default() });

        let halves = |look: LightLooks| {
            let bytes = look.packed();
            let first = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
            assert_eq!(first >> 29, look.groups.other_than_usual());
            // Signed, as the shader takes them out.
            let (curve, shine) = (first as u16 as i16 as f32 / 32767.0, ((first << 3) as i32 >> 19) as f32 / 4095.0);
            (curve * (MOST_FADE_CURVE - FADE_CURVE), shine, f32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]))
        };
        let (curve, shine, bounce) = halves(even);
        assert!((curve - 6.0).abs() < 1e-3 && shine == -1.0 && bounce == -1.0, "{curve}, {shine}, {bounce}");
        let low = LightLooks::new(true, LEAST_FADE_CURVE, MOST_SHINE, MOST_BOUNCE, 0.0, LightGroups::new(false, true, true));
        assert!((halves(low).0 + 1.5).abs() < 1e-3 && halves(low).1 == 1.0 && halves(low).2 == 5.0);
        for groups in [LightGroups::new(false, false, false), LightGroups::new(true, true, true)] {
            let alone = LightLooks::of_spot(&NosSpotLight { groups, ..default() });
            assert_eq!(halves(alone), (0.0, 0.0, 0.0));
            assert_ne!(alone.packed(), [0; 8]);
        }
        // Baked and Both are told apart from the bounce, whatever it is.
        let kind = |mode: LightMobility, bounce: f32| {
            let bytes = LightLooks::of_point(&NosPointLight { mode, bounce, ..default() }).packed();
            let sent = f32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
            // As `baked_kind` in the shader.
            let kind = ((sent + 8.0) / BAKED_STEP).floor().max(0.0);
            (kind as u32, sent - kind * BAKED_STEP)
        };
        for bounce in [0.0, 1.0, MOST_BOUNCE] {
            assert_eq!(kind(LightMobility::Dynamic, bounce), (0, bounce - 1.0));
            assert_eq!(kind(LightMobility::Baked, bounce), (1, bounce - 1.0));
            assert_eq!(kind(LightMobility::Both, bounce), (2, bounce - 1.0));
        }
        assert_ne!(LightLooks::of_point(&NosPointLight { mode: LightMobility::Baked, ..default() }).packed(), [0; 8], "sent");
        let bulb = |bulb_size: f32| LightLooks::of_spot(&NosSpotLight { bulb_size, ..default() });
        assert_eq!(f32::from_le_bytes(bulb(0.3).packed_bulb()), -0.15, "half of it, told from Bevy's");
        assert_eq!((bulb(0.3).packed(), bulb(0.0).packed_bulb()), ([0; 8], [0; 4]));
    }

    /// The numbers the shaders unpack with, and where they're written.
    #[test]
    fn the_shaders_read_what_is_written() {
        assert_eq!(GpuClusterableObject::min_size().get(), 80, "Bevy's light changed: is there still room in it?");
        assert_eq!((left_over(0), left_over(2)), (72, 232));
        assert_eq!(soft_shadow_size(1), 144);
        let most = MOST_FADE_CURVE - FADE_CURVE;
        for (shader, number) in [(include_str!("nos_vertex_lit.wgsl"), "packed"), (include_str!("volumetric_fog.wgsl"), "(*light).texture_index")] {
            let unpacked = format!("unpack2x16snorm({number}).x * {most:.1}");
            assert!(shader.contains(&unpacked), "{unpacked}");
        }
        assert!(include_str!("nos_vertex_lit.wgsl").contains(&format!("const BAKED_STEP: f32 = {BAKED_STEP:.1};")));
    }
}
