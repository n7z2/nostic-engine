//! Works out a level's lightmaps and light probes: the light of its Baked lights
//! on each texel of each static object, with soft shadows and the light bounced
//! off what it lands on, packed on as few textures as it takes; and the same in
//! a grid over the level for what moves.
//!
//! A texel gets what the same light lit per pixel in real time gives a matte
//! surface there (Bevy's light, its falloff, a spot's cone, a tube as its row of
//! lights, Fades evenly with its Fade curve), times how much of the lamp it sees:
//! rays from around the texel to points over the lamp (its Bulb size, or the
//! bake's [`BakeSettings::light_radius`]), as the vertex bake's. Only static
//! objects stop light ([`StaticOccluders`]), as in the vertex bake.
//!
//! Then the light bounced once, as the vertex bake's: each static object gives
//! back the light it gets from the lamps (each texel of its lightmap, or its
//! corners where it has none: [`GivenBack`]) times its colour and each lamp's
//! Bounce (a spot's too), and each texel gathers it from all around
//! ([`BakeSettings::bounce_samples`]), darkened in corners and where things are
//! close by ([`BakeSettings::ao_samples`], as Unreal's Lightmass darkens its
//! indirect light with its ambient occlusion). That's in place of the share
//! a light gives back from the room when lit in real time
//! ([`crate::render::lighting::BOUNCED_LIGHT`]).
//!
//! Light probes ([`ProbeGrid`], Unreal: Volumetric Lightmap): a grid over the
//! static objects, each probe the light a matte surface there would get facing
//! each of the six ways along the axes: bounced, and straight from each Baked
//! light in group 1 alone ([`LightKey`]: those need no real-time light per pixel
//! then; Both lights' own light stays live on what moves). Probes inside
//! something take their neighbours'.
//!
//! The light is kept as it is after the cameras' usual exposure (as the engine's
//! own light numbers are), so the per-pixel shader multiplies it by the view's
//! exposure over that ([`BAKED_EXPOSURE`]).

use std::f32::consts::PI;

use bevy::{math::Affine3A, prelude::*};

use super::unwrap::{in_rows, texels_of, unwrap, Texel, Unwrapped};
use crate::{
    bake::{bits_of, disc, hash_of, hemisphere_dirs, per_vertex, shape_of, surface_points, BakeProgress, BakeSettings, Shading, StaticOccluders, SurfaceInput},
    render::{
        lighting::{even_fade, lumens, sun_lux, tube_light_part_offset, tube_light_parts},
        light_groups::LightGroups,
        linear_rgb, LightMobility, NosEnvironment, NosPointLight,
    },
};

/// The cameras' usual exposure: what the light in a lightmap has been through.
pub(crate) fn baked_exposure() -> f32 {
    bevy::render::camera::Exposure::default().exposure()
}

/// The smallest page lightmaps are packed on, in texels across.
const LEAST_PAGE: u32 = 64;
/// Pages are as wide as their objects' squares need, in steps of this many
/// texels (a row of them is then 256 bytes, as graphics cards copy rows).
const PAGE_STEP: u32 = 64;
/// The biggest.
pub(crate) const MOST_PAGE: u32 = 2048;

/// A light as the lightmap bake takes it: a Baked or Both light, as it is lit per pixel.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PixelLamp {
    /// Its lights: one, or a tube's row ([`tube_light_parts`]), each where it is.
    parts: Vec<Vec3>,
    /// Along the tube, from one part's middle to the end of its share.
    along: Vec3,
    /// Linear: its colour, with its Warmth's.
    colour: Vec3,
    /// Bevy's lumens of each part.
    lumens: f32,
    range: f32,
    /// A spot's way, and Bevy's scale and offset of its cone.
    spot: Option<(Vec3, f32, f32)>,
    fades_evenly: bool,
    curve: f32,
    /// How much of its light comes back from what it lights (its Bounce).
    bounce: f32,
    shadows: bool,
    /// How far from its middle the rays end, over the lamp.
    radius: f32,
    pub(crate) groups: LightGroups,
    /// Which light it is, if its own light goes into the light probes too: a
    /// Baked light in group 1 only ([`LightKey::of`]).
    pub(crate) key: Option<LightKey>,
    /// Which light it is, whatever it is ([`LightKey::at`]), and how its light
    /// looks ([`LightKey::look_of`]): to know it changed since.
    pub(crate) id: (LightKey, u64),
}

/// A Baked light whose own light the light probes hold, so that lit per pixel it
/// needs no real-time light (Unreal: a Static light): known by where it was and
/// what shape its light is (a spot's cone, a tube's length), as an object knows
/// its lightmap ([`SurfaceKey`]). One moved since, or made another shape, isn't
/// it any longer and is lit in real time again.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct LightKey {
    pub at: [u32; 12],
    pub shape: u64,
}

impl LightKey {
    /// The key of `light` where `at` puts it, if its own light goes into the
    /// light probes: a Baked light (not Both, whose light stays live on what
    /// moves) in group 1 only (the probes light everything, whatever its groups,
    /// so a light kept to some objects stays live).
    pub(crate) fn of(light: &NosPointLight, at: &GlobalTransform) -> Option<Self> {
        (light.mode == LightMobility::Baked && light.groups.is_default()).then(|| Self::at(light, &at.affine()))
    }

    pub(crate) fn at(light: &NosPointLight, affine: &Affine3A) -> Self {
        let cone = light.angle.map_or(u64::MAX, |angle| u64::from(angle.to_bits()));
        Self { at: bits_of(affine), shape: hash_of([cone, u64::from(light.length.to_bits())].into_iter()) }
    }

    /// What the light a bake takes of `light` looks like, but where it is and
    /// its shape: its colour (with its Warmth's), brightness, reach, Fades
    /// evenly and its curve, Bounce, Bulb size, Shadows, Light groups and
    /// Mobility. Another number: it was changed since it was baked.
    pub(crate) fn look_of(light: &NosPointLight) -> u64 {
        let colour = linear_rgb(light.shining_colour()).to_array().map(|c| u64::from(c.to_bits()));
        let numbers = [light.intensity, light.range, light.fade_curve, light.bounce, light.bulb_size].map(|v| u64::from(v.to_bits()));
        let switches = [u64::from(light.fades_evenly), u64::from(light.shadows), u64::from(light.groups.other_than_usual()), light.mode as u64];
        hash_of(colour.into_iter().chain(numbers).chain(switches))
    }
}

/// The level's sun or moon as the lightmap bake takes it: its Directional Light
/// when it's Baked or Both and no Sky's time of day moves it
/// ([`NosEnvironment::sun_mobility`]), lighting everything (it has no Light
/// groups), from far away along one way, with shadows a little soft at their
/// edge ([`SUN_SPREAD`]), giving back all its light (it has no Bounce).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SunLamp {
    /// Towards it.
    to_sun: Vec3,
    /// What it gives a matte surface facing it, as lit per pixel through the
    /// usual exposure: Bevy's sun of [`sun_lux`] on a surface of `1 / π`.
    light: Vec3,
    shadows: bool,
    /// Which sun it is and how it looks ([`SunKey`]).
    pub(crate) key: SunKey,
    /// Its own light goes into the light probes too: Baked (Both stays live on
    /// what moves).
    pub(crate) in_probes: bool,
}

/// A baked sun, as an object knows its lightmap: the way to it, and how its light
/// looks (its colour and brightness, Shadows and Mobility). Another: changed since.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SunKey {
    pub way: [u32; 3],
    pub look: u64,
}

impl SunKey {
    /// Whether `other` is this sun: the way to it within `near`, the same look.
    pub(crate) fn is(&self, other: &SunKey, near: f32) -> bool {
        let off = self.way.iter().zip(other.way).map(|(a, b)| (f32::from_bits(*a) - f32::from_bits(b)).abs()).fold(0.0, f32::max);
        off <= near && self.look == other.look
    }
}

/// How far, as a share of the way, a ray towards the sun may be turned: about
/// its disc's size seen from here (Unreal's Source Angle, 0.5357°), so its
/// shadows are a little soft far from what casts them.
const SUN_SPREAD: f32 = 0.0047;
/// How far a ray towards the sun looks for something in the way, metres.
const SUN_REACH: f32 = 1.0e4;

impl SunLamp {
    /// The sun `env` gives, if it's baked: `None` for a Dynamic one (also one
    /// a time of day moves) or one that gives no light.
    pub(crate) fn new(env: &NosEnvironment) -> Option<Self> {
        if env.sun_mobility == LightMobility::Dynamic || env.sun_intensity <= 0.0 {
            return None;
        }
        let to_sun = (-env.sun_direction).try_normalize()?;
        let light = linear_rgb(env.sun_color) * (sun_lux(env.sun_intensity) / PI * baked_exposure());
        let look = hash_of(light.to_array().map(|c| u64::from(c.to_bits())).into_iter().chain([u64::from(env.sun_shadows), env.sun_mobility as u64]));
        let key = SunKey { way: to_sun.to_array().map(f32::to_bits), look };
        Some(Self { to_sun, light, shadows: env.sun_shadows, key, in_probes: env.sun_mobility == LightMobility::Baked })
    }

    /// How much of the sun is seen from `starts` (rays towards it, each turned a
    /// little over its disc): 1 without shadows.
    fn seen_from(&self, starts: &[Vec3], spread: &[Vec2], occluders: &StaticOccluders, bias: f32) -> f32 {
        if !self.shadows || starts.is_empty() {
            return 1.0;
        }
        let (t, b) = self.to_sun.any_orthonormal_pair();
        let seen = starts
            .iter()
            .enumerate()
            .filter(|(i, start)| {
                let over = spread.get((i * 7 + 3) % spread.len().max(1)).copied().unwrap_or_default() * SUN_SPREAD;
                let way = (self.to_sun + t * over.x + b * over.y).normalize();
                !occluders.hit_within(**start + way * bias, way, SUN_REACH)
            })
            .count();
        seen as f32 / starts.len() as f32
    }
}

impl PixelLamp {
    /// `None` for a Dynamic light, which isn't baked.
    pub(crate) fn new(light: &NosPointLight, at: &GlobalTransform, settings: &BakeSettings) -> Option<Self> {
        if light.mode == LightMobility::Dynamic {
            return None;
        }
        let (_, rotation, middle) = at.to_scale_rotation_translation();
        let count = tube_light_parts(light.length);
        let tube = rotation * Vec3::X;
        let parts = (0..count).map(|i| middle + tube * tube_light_part_offset(light.length, count, i)).collect();
        let spot = light.angle.map(|angle| {
            // As Bevy's spot light, its inner angle half its outer (`lighting::spot`).
            let outer = angle.to_radians().clamp(0.0, PI / 2.0);
            let scale = 1.0 / (((outer * 0.5).cos() - outer.cos()).max(1e-4));
            (rotation * Vec3::NEG_Z, scale, -outer.cos() * scale)
        });
        Some(Self {
            parts,
            along: tube * light.length.max(0.0) / count as f32 / 2.0,
            colour: linear_rgb(light.shining_colour()),
            lumens: lumens(light.intensity, light.range) / count as f32,
            range: light.range.max(1e-3),
            spot,
            fades_evenly: light.fades_evenly,
            curve: crate::render::clamp_fade_curve(light.fade_curve),
            bounce: crate::render::clamp_bounce(light.bounce),
            shadows: light.shadows,
            radius: (crate::render::clamp_bulb_size(light.bulb_size) / 2.0).max(settings.light_radius),
            groups: light.groups,
            key: LightKey::of(light, at),
            id: (LightKey::at(light, &at.affine()), LightKey::look_of(light)),
        })
    }

    /// Something to sort by: the same lamps in the same order, however they were loaded.
    fn order(&self) -> Vec<u32> {
        let mut key: Vec<u32> = self.parts.iter().flat_map(|p| p.to_array()).chain(self.along.to_array()).chain(self.colour.to_array()).map(f32::to_bits).collect();
        key.extend([self.lumens, self.range, self.curve, self.bounce, self.radius].map(f32::to_bits));
        key.extend([u32::from(self.fades_evenly), u32::from(self.shadows), self.groups.other_than_usual(), u32::from(self.key.is_some())]);
        key
    }

    /// The light one part at `part` gives a matte surface at `at` facing `normal`
    /// if nothing is in the way, as lit per pixel: through the usual exposure, to
    /// be multiplied by the surface's colour.
    fn light_at(&self, part: Vec3, at: Vec3, normal: Vec3) -> Vec3 {
        let to_light = part - at;
        let distance_squared = to_light.length_squared();
        let distance = distance_squared.sqrt();
        if distance >= self.range {
            return Vec3::ZERO;
        }
        let candela = self.lumens / (4.0 * PI);
        // Bevy's `getDistanceAttenuation`.
        let share = distance_squared / (self.range * self.range);
        let smooth = (1.0 - share * share).clamp(0.0, 1.0);
        let falloff = smooth * smooth / distance_squared.max(1e-4);
        let even = if self.fades_evenly { even_fade(self.range, distance, self.curve) } else { 1.0 };
        let cone = self.spot.map_or(1.0, |(way, scale, offset)| {
            let inside = (way.dot(-to_light / distance.max(1e-6)) * scale + offset).clamp(0.0, 1.0);
            inside * inside
        });
        let facing = normal.dot(to_light / distance.max(1e-6)).max(0.0);
        self.colour * (candela / PI * falloff * facing * even * cone * baked_exposure())
    }
}

/// One object's lightmap, as baked.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct BakedSurface {
    /// Which object it's for: where it is and its mesh's shape.
    pub key: SurfaceKey,
    pub resolution: u32,
    pub texels_per_metre: f32,
    /// Its light, row by row (linear, through the usual exposure).
    pub light: Vec<Vec3>,
    /// How many of its texels show part of it.
    pub shown: usize,
}

/// Which object a lightmap is for: where it was and its mesh's shape when it was
/// baked. One moved since, or whose model changed, isn't it any longer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SurfaceKey {
    pub at: [u32; 12],
    pub shape: u64,
}

impl SurfaceKey {
    pub(crate) fn of(mesh: &Mesh, affine: &Affine3A) -> Self {
        Self { at: bits_of(affine), shape: shape_of(mesh) }
    }

    /// Where it was when baked.
    pub(crate) fn affine(&self) -> Affine3A {
        Affine3A::from_cols_array(&self.at.map(f32::from_bits))
    }
}

/// What a lightmap bake needs, taken from the level as it starts.
pub(crate) struct LightmapInput {
    pub surfaces: Vec<SurfaceInput>,
    pub shading: Shading,
    pub lamps: Vec<PixelLamp>,
    /// The sun or moon, when it's baked.
    pub sun: Option<SunLamp>,
    pub settings: BakeSettings,
    /// The level's Bake Bounds, each from a box 1 across around the middle to
    /// where it is ([`BakeBounds`](super::BakeBounds)): the light probes fill
    /// them and the bounce is gathered only in them. None: everywhere.
    pub bounds: Vec<Affine3A>,
}

impl LightmapInput {
    /// The same level, the same order, the same light ([`crate::bake`]'s reasons).
    fn put_in_order(&mut self) {
        self.surfaces.sort_by_cached_key(|s| (bits_of(&s.affine), shape_of(&s.mesh), s.blocks, s.lit, s.groups, s.lightmap_texels.map(f32::to_bits), s.look));
        self.bounds.sort_by_cached_key(bits_of);
        let mut first: bevy::platform::collections::HashMap<Entity, [u32; 12]> = default();
        for (copy, _, affine) in &self.shading {
            let at = bits_of(affine);
            first.entry(*copy).and_modify(|first| *first = at.min(*first)).or_insert(at);
        }
        self.shading.sort_by_cached_key(|(copy, mesh, affine)| (first[copy], *copy, bits_of(affine), shape_of(mesh)));
        self.lamps.sort_by_cached_key(PixelLamp::order);
    }
}

/// A texture of lightmaps, in [`TextureFormat::Rgb9e5Ufloat`](bevy::render::render_resource::TextureFormat).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Page {
    pub side: u32,
    pub texels: Vec<u32>,
}

/// Where on which page an object's lightmap is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Placed {
    pub page: u32,
    /// Its square's corner nearest the page's start, in texels.
    pub corner: UVec2,
    pub resolution: u32,
    pub texels_per_metre: f32,
}

/// What a finished lightmap bake gives.
#[derive(Debug)]
pub(crate) struct LightmapOutput {
    pub pages: Vec<Page>,
    pub placed: Vec<(SurfaceKey, Placed)>,
    /// Texels that show part of an object.
    pub texels: usize,
    pub probes: Option<ProbeGrid>,
    /// The lights whose own light the probes hold ([`LightKey`]), in order.
    pub lights: Vec<LightKey>,
    /// Every light baked, and how its light looked ([`PixelLamp::id`]), in order.
    pub lamps: Vec<(LightKey, u64)>,
    /// The static objects taken that got no lightmap (unlit ones, those it
    /// couldn't lay out), in order: with those in `placed`, what was baked.
    pub others: Vec<SurfaceKey>,
    /// How each in `placed`, then each in `others`, looked
    /// ([`SurfaceInput::look`](crate::bake::SurfaceInput), with its texels a metre).
    pub looks: Vec<u64>,
    /// The sun baked, and whether its own light is in the probes too.
    pub sun: Option<(SunKey, bool)>,
    /// Of every page's texels, where each object is, the probes and those lights:
    /// the same light, the same number.
    pub fingerprint: u64,
}

/// Light probes in a grid over the level (Unreal: Volumetric Lightmap; Bevy:
/// an irradiance volume): at each, the light a matte surface there would get
/// facing each of the six ways along the axes, in Bevy's ambient cubes.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ProbeGrid {
    /// How many along x, y and z.
    pub count: UVec3,
    /// The grid's corner: the first probe is half a `spacing` in from it.
    pub corner: Vec3,
    /// Metres between probes.
    pub spacing: f32,
    /// Probe by probe, x first, then y, then z: facing +X, -X, +Y, -Y, +Z, -Z
    /// (linear light, through the usual exposure, in [`rgb9e5`]).
    pub light: Vec<[u32; 6]>,
}

impl ProbeGrid {
    /// Where probe `i` is.
    pub(crate) fn at(&self, i: usize) -> Vec3 {
        let (x, y, z) = (i as u32 % self.count.x, i as u32 / self.count.x % self.count.y, i as u32 / (self.count.x * self.count.y));
        self.corner + (UVec3::new(x, y, z).as_vec3() + 0.5) * self.spacing
    }

    /// The box the grid fills.
    pub(crate) fn size(&self) -> Vec3 {
        self.count.as_vec3() * self.spacing
    }

    /// The light of the probe nearest `at` on a surface facing `normal`, blended
    /// between the axes as the per-pixel shader does it (Valve's ambient cube).
    #[cfg(test)]
    pub(crate) fn light_at(&self, at: Vec3, normal: Vec3) -> Vec3 {
        let cell = ((at - self.corner) / self.spacing - 0.5).round().clamp(Vec3::ZERO, (self.count - 1).as_vec3()).as_uvec3();
        let light = self.light[(cell.x + self.count.x * (cell.y + self.count.y * cell.z)) as usize].map(from_rgb9e5);
        let n = normal.normalize();
        let side = |axis: usize, value: f32| if value >= 0.0 { light[axis * 2] } else { light[axis * 2 + 1] };
        side(0, n.x) * n.x * n.x + side(1, n.y) * n.y * n.y + side(2, n.z) * n.z * n.z
    }
}

/// The most light probes a level's grid has: past that they're further apart.
pub(crate) const MOST_PROBES: u32 = 32 * 32 * 32;
/// The most along one way (a 3D texture is at most 2048 across, three of them deep).
pub(crate) const MOST_PROBES_ACROSS: u32 = 256;

/// Bakes `input`'s lightmaps and light probes, on this thread and the compute
/// pool. `None` if the bake was dropped first.
pub(crate) fn bake_lightmaps(mut input: LightmapInput, progress: &BakeProgress) -> Option<LightmapOutput> {
    input.put_in_order();
    let settings = &input.settings;
    let objects = input.surfaces.iter().map(|s| (&*s.mesh, s.affine, s.blocks));
    let shading = input.shading.iter().map(|(copy, mesh, affine)| (*copy, &**mesh, *affine));
    let mut occluders = StaticOccluders::with_blockers(objects, shading);
    let spread = disc(settings.shadow_samples.max(1));
    // Each lit object's UVs first: their texels are what's counted.
    let mut unwrapped = Vec::new();
    let mut not_own = 0;
    for surface in input.surfaces.iter().filter(|s| s.lit) {
        let scale = surface.affine.to_scale_rotation_translation().0;
        match unwrap(&surface.mesh, scale, surface.lightmap_texels.unwrap_or(settings.lightmap_texels_per_metre)) {
            Some(made) => {
                not_own += usize::from(!made.own() && surface.mesh.attribute(Mesh::ATTRIBUTE_UV_1).is_some());
                unwrapped.push((surface, made));
            }
            None => warn!("No lightmap for a mesh of {} corners: in too many pieces", surface.mesh.count_vertices()),
        }
        if progress.is_dropped() {
            return None;
        }
    }
    if not_own > 0 {
        warn!(
            "{not_own} objects have a second UV map that overlaps itself or leaves 0 to 1, so it isn't their \
             lightmap's: the engine made theirs"
        );
    }
    let grid = probe_grid(&input.surfaces, &input.bounds, settings);
    let texels: usize = unwrapped.iter().map(|(_, u)| (u.resolution * u.resolution) as usize).sum();
    // Objects without a lightmap give back light from their corners.
    let lightmapped: Vec<bool> = input.surfaces.iter().map(|s| unwrapped.iter().any(|(u, _)| std::ptr::eq(*u, s))).collect();
    let corners: Vec<(&SurfaceInput, bool, Vec<(Vec3, Vec3)>)> = input
        .surfaces
        .iter()
        .zip(&lightmapped)
        .filter_map(|(s, lightmapped)| Some((s, *lightmapped, surface_points(&s.mesh, &s.affine, settings.shadow_bias)?.1)))
        .collect();
    let vertices: usize = corners.iter().filter(|(_, lightmapped, _)| !lightmapped).map(|(.., c)| c.len()).sum();
    progress.set_total(2 * texels + vertices + grid.as_ref().map_or(0, |g| g.count.element_product() as usize));

    // First what reaches each texel from the lamps of its Light groups, and what
    // it gives back (times each lamp's Bounce).
    let mut direct = Vec::with_capacity(unwrapped.len());
    for (surface, unwrapped) in &unwrapped {
        let lamps: Vec<&PixelLamp> = input.lamps.iter().filter(|lamp| lamp.groups.shares(surface.groups)).collect();
        let lights = Lights { lamps: &lamps, sun: input.sun.as_ref() };
        direct.push(direct_light(surface, unwrapped, lights, &occluders, &spread, settings, progress)?);
    }
    // The same at the corners of what has no lightmap. What comes back from
    // anything goes to everything, whatever its groups.
    let mut bounced = Vec::new();
    for (surface, lightmapped, points) in &corners {
        if *lightmapped {
            bounced.extend(std::iter::repeat_n(Vec3::ZERO, points.len()));
            continue;
        }
        let lamps: Vec<&PixelLamp> = input.lamps.iter().filter(|lamp| lamp.groups.shares(surface.groups)).collect();
        let lights = Lights { lamps: &lamps, sun: input.sun.as_ref() };
        let back = per_vertex(points, |origin, normal| lamps_light(origin, normal, lights, &occluders, &spread, settings.shadow_spread, settings).1, progress)?;
        let colours = surface.colors.iter().chain(std::iter::repeat(&surface.colors[0]));
        bounced.extend(back.into_iter().zip(colours).map(|(light, colour)| light * *colour));
    }
    occluders.set_bounced(bounced);
    let given = GivenBack::new(&input.surfaces, &lightmapped, &unwrapped, &direct, &occluders);

    // Then the light bounced to each texel, and to each probe.
    let around = Around::new(settings);
    let into_bounds: Vec<Affine3A> = input.bounds.iter().map(Affine3A::inverse).collect();
    let inside = |at: Vec3| into_bounds.is_empty() || into_bounds.iter().any(|into| in_box(into, at));
    let mut baked = Vec::new();
    for ((surface, unwrapped), direct) in unwrapped.iter().zip(&direct) {
        baked.push(surface_light(surface, unwrapped, direct, &given, &around, &inside, settings, progress)?);
    }
    // Baked lights' own light too (a Baked sun's), where what moves takes it from the probes.
    let in_probes: Vec<&PixelLamp> = input.lamps.iter().filter(|lamp| lamp.key.is_some()).collect();
    let sun_in_probes = input.sun.as_ref().filter(|sun| sun.in_probes);
    let probes = match grid {
        Some(grid) => {
            let direct = |at: Vec3| probe_direct(at, &in_probes, sun_in_probes, given.occluders, &spread, settings);
            Some(probe_light(grid, &given, &around, direct, progress)?)
        }
        None => None,
    };
    // Without probes their light is nowhere but on the lightmaps: they stay live.
    let lights = if probes.is_some() { in_probes.iter().filter_map(|lamp| lamp.key).collect() } else { Vec::new() };
    let looks: bevy::platform::collections::HashMap<SurfaceKey, u64> = input.surfaces.iter().map(|s| (SurfaceKey::of(&s.mesh, &s.affine), s.look_with(settings))).collect();
    let mut output = packed(baked, probes, lights);
    output.lamps = input.lamps.iter().map(|lamp| lamp.id).collect();
    output.lamps.sort_unstable();
    output.others = input.surfaces.iter().zip(&lightmapped).filter(|(_, l)| !**l).map(|(s, _)| SurfaceKey::of(&s.mesh, &s.affine)).collect();
    output.others.sort_unstable();
    output.looks = output.placed.iter().map(|(key, _)| key).chain(&output.others).map(|key| looks.get(key).copied().unwrap_or_default()).collect();
    output.sun = input.sun.as_ref().map(|sun| (sun.key, sun.in_probes && output.probes.is_some()));
    let more = output.lamps.iter().flat_map(|(key, look)| key.at.into_iter().map(u64::from).chain([key.shape, *look]));
    let more = more.chain(output.others.iter().flat_map(|key| key.at.into_iter().map(u64::from).chain([key.shape])));
    let sun = output.sun.iter().flat_map(|(key, in_probes)| key.way.into_iter().map(u64::from).chain([key.look, u64::from(*in_probes)]));
    let more: Vec<u64> = more.chain(output.looks.iter().copied()).chain(sun).collect();
    output.fingerprint = hash_of([output.fingerprint].into_iter().chain(more));
    Some(output)
}

/// The lights that reach a surface: its lamps (those of its Light groups), and
/// the sun when it's baked.
#[derive(Clone, Copy)]
struct Lights<'a> {
    lamps: &'a [&'a PixelLamp],
    sun: Option<&'a SunLamp>,
}

/// Whether `at` is in a Bake Bounds: `into` takes it from the world into the
/// box 1 across around the middle the Bake Bounds is made from.
pub(crate) fn in_box(into: &Affine3A, at: Vec3) -> bool {
    let local = into.transform_point3(at);
    local.is_finite() && local.abs().max_element() <= 0.5
}

/// What reaches one object's texels straight from the lamps ([`lamps_light`]),
/// the texels on it and where they start their rays from.
struct DirectLight {
    /// Each texel on it: where in its square, and where it's lit from.
    shown: Vec<(usize, (Vec3, Vec3))>,
    /// Of each of those, the light and what it gives back.
    light: Vec<(Vec3, Vec3)>,
}

/// [`DirectLight`] for one object.
fn direct_light(
    surface: &SurfaceInput,
    unwrapped: &Unwrapped,
    lamps: Lights,
    occluders: &StaticOccluders,
    spread: &[Vec2],
    settings: &BakeSettings,
    progress: &BakeProgress,
) -> Option<DirectLight> {
    let texels = texels_of(&surface.mesh, unwrapped, &surface.affine);
    let side = unwrapped.resolution as usize;
    progress.done.fetch_add(texels.iter().filter(|t| t.is_none()).count(), std::sync::atomic::Ordering::Relaxed);
    let found: Vec<(usize, Texel)> = texels.iter().enumerate().filter_map(|(i, t)| Some((i, (*t)?))).collect();
    // Where rays start: around the texel, about as far as it is wide.
    let texel_size = if unwrapped.own() {
        // Its own UVs: as wide as the object's square over its texels, about.
        let (low, high) = found.iter().fold((Vec3::INFINITY, Vec3::NEG_INFINITY), |(l, h), (_, t)| (l.min(t.at), h.max(t.at)));
        ((high - low).max_element() / side as f32).max(0.01)
    } else {
        1.0 / unwrapped.texels_per_metre
    };
    let shown: Vec<(usize, (Vec3, Vec3))> = found.iter().map(|(i, t)| (*i, (t.at + t.normal * settings.shadow_bias, t.normal))).collect();
    let points: Vec<(Vec3, Vec3)> = shown.iter().map(|(_, p)| *p).collect();
    let light = per_vertex(&points, |origin, normal| lamps_light(origin, normal, lamps, occluders, spread, texel_size, settings), progress)?;
    Some(DirectLight { shown, light })
}

/// What the static objects give back where light from around a point comes off
/// them: from the texel of its lightmap there, else from the corners of the
/// triangle there ([`StaticOccluders::given_back_by`]).
struct GivenBack<'a> {
    occluders: &'a StaticOccluders,
    /// Each object's first triangle among the occluders', in their order.
    first: Vec<u32>,
    /// Of each object with a lightmap: its lightmap UVs at each of its triangles'
    /// corners, its square's side, the light each texel gives back (before its
    /// colour, empty ones filled from beside them), its triangles and colours.
    objects: Vec<Option<GivingObject>>,
}

struct GivingObject {
    corners: Vec<Vec2>,
    side: usize,
    back: Vec<Vec3>,
    triangles: Vec<[u32; 3]>,
    colours: Vec<Vec3>,
}

impl<'a> GivenBack<'a> {
    fn new(surfaces: &[SurfaceInput], lightmapped: &[bool], unwrapped: &[(&SurfaceInput, Unwrapped)], direct: &[DirectLight], occluders: &'a StaticOccluders) -> Self {
        let mut first = Vec::new();
        let mut objects = Vec::new();
        let mut triangles_so_far = 0u32;
        let mut done = unwrapped.iter().zip(direct);
        for (surface, lightmapped) in surfaces.iter().zip(lightmapped) {
            let positions = match surface.mesh.attribute(Mesh::ATTRIBUTE_POSITION) {
                Some(bevy::render::mesh::VertexAttributeValues::Float32x3(positions)) => positions.len(),
                // Not among the occluders.
                _ => {
                    if *lightmapped {
                        done.next();
                    }
                    continue;
                }
            };
            let triangles: Vec<[u32; 3]> = crate::bake::triangles_of(&surface.mesh, positions).collect();
            first.push(triangles_so_far);
            triangles_so_far += triangles.len() as u32;
            let object = lightmapped.then(|| done.next()).flatten().and_then(|((_, unwrapped), direct)| {
                // Its UVs are for every triangle (none with corners it hasn't).
                if unwrapped.corners.len() != triangles.len() * 3 {
                    return None;
                }
                let side = unwrapped.resolution as usize;
                let mut back = vec![None; side * side];
                for ((i, _), (_, given)) in direct.shown.iter().zip(&direct.light) {
                    back[*i] = Some(*given);
                }
                let colours = surface.colors.clone();
                Some(GivingObject { corners: unwrapped.corners.clone(), side, back: filled_in(back, side, 2), triangles, colours })
            });
            objects.push(object);
        }
        Self { occluders, first, objects }
    }

    /// The light coming from `dir` to `origin` off the first surface there, or
    /// `None` if there's only sky.
    fn from(&self, origin: Vec3, dir: Vec3) -> Option<Vec3> {
        let Some((triangle, at)) = self.occluders.first_front(origin, dir)? else { return Some(Vec3::ZERO) };
        let object = self.first.partition_point(|first| *first <= triangle).checked_sub(1);
        let Some((which, giving)) = object.and_then(|o| Some((o, self.objects.get(o)?.as_ref()?))) else {
            return Some(self.occluders.given_back_by(triangle));
        };
        let local = (triangle - self.first[which]) as usize;
        let Some(corners) = self.occluders.corners_of(triangle) else { return Some(Vec3::ZERO) };
        let weights = weights_in(corners, at);
        let uv = (0..3).map(|i| giving.corners[local * 3 + i] * weights[i]).sum::<Vec2>();
        let texel = (uv * giving.side as f32).floor().clamp(Vec2::ZERO, Vec2::splat(giving.side as f32 - 1.0)).as_uvec2();
        let colour = match giving.colours.as_slice() {
            [one] => *one,
            colours => (0..3).map(|i| colours.get(giving.triangles[local][i] as usize).copied().unwrap_or(Vec3::ONE) * weights[i]).sum(),
        };
        Some(giving.back[texel.y as usize * giving.side + texel.x as usize] * colour)
    }
}

/// How much of each of a triangle's corners make up `at` on it (they add up to 1).
fn weights_in([a, b, c]: [Vec3; 3], at: Vec3) -> [f32; 3] {
    let (ab, ac, ap) = (b - a, c - a, at - a);
    let (d00, d01, d11, d20, d21) = (ab.dot(ab), ab.dot(ac), ac.dot(ac), ap.dot(ab), ap.dot(ac));
    let det = d00 * d11 - d01 * d01;
    if det.abs() < 1e-12 {
        return [1.0 / 3.0; 3];
    }
    let v = ((d11 * d20 - d01 * d21) / det).clamp(0.0, 1.0);
    let w = ((d00 * d21 - d01 * d20) / det).clamp(0.0, 1.0 - v);
    [1.0 - v - w, v, w]
}

/// The ways light is gathered from all around a point: for bounced light, and to
/// see how close things are ([`BakeSettings::ao_samples`]).
struct Around {
    bounce: Vec<Vec3>,
    occlusion: Vec<Vec3>,
    strength: f32,
}

impl Around {
    fn new(settings: &BakeSettings) -> Self {
        Self { bounce: hemisphere_dirs(settings.bounce_samples), occlusion: hemisphere_dirs(settings.ao_samples), strength: settings.bounce_strength }
    }

    /// The light bounced to a surface at `origin` facing `normal` from what's
    /// around it, darkened by how much is within `occlusion` (none: not at all).
    fn bounced(&self, origin: Vec3, normal: Vec3, given: &GivenBack, occlusion: Option<(f32, f32)>) -> Vec3 {
        if self.bounce.is_empty() {
            return Vec3::ZERO;
        }
        let (t, b) = normal.any_orthonormal_pair();
        let turn = |d: &Vec3| t * d.x + b * d.y + normal * d.z;
        let reflected: Vec3 = self.bounce.iter().filter_map(|d| given.from(origin, turn(d))).sum();
        let mut light = reflected * self.strength / self.bounce.len() as f32;
        if let Some((distance, strength)) = occlusion.filter(|_| !self.occlusion.is_empty()) {
            let occluded = self.occlusion.iter().filter(|d| given.occluders.hit_within(origin, turn(d), distance)).count();
            light *= 1.0 - strength * occluded as f32 / self.occlusion.len() as f32;
        }
        light
    }
}

/// The light of one object's texels, straight from the lamps and bounced, its
/// empty ones filled from beside them.
#[allow(clippy::too_many_arguments)]
fn surface_light(
    surface: &SurfaceInput,
    unwrapped: &Unwrapped,
    direct: &DirectLight,
    given: &GivenBack,
    around: &Around,
    inside: &(dyn Fn(Vec3) -> bool + Sync),
    settings: &BakeSettings,
    progress: &BakeProgress,
) -> Option<BakedSurface> {
    let side = unwrapped.resolution as usize;
    progress.done.fetch_add(side * side - direct.shown.len(), std::sync::atomic::Ordering::Relaxed);
    let occlusion = Some((settings.ao_distance, settings.ao_strength));
    let points: Vec<(Vec3, Vec3)> = direct.shown.iter().map(|(_, p)| *p).collect();
    // Gathered only within the Bake Bounds (Unreal: outside its Lightmass
    // Importance Volume, only a little bounce): outside them, their direct light.
    let bounced = per_vertex(&points, |origin, normal| if inside(origin) { around.bounced(origin, normal, given, occlusion) } else { Vec3::ZERO }, progress)?;
    let mut light = vec![None; side * side];
    for (((i, _), (lit, _)), bounced) in direct.shown.iter().zip(&direct.light).zip(bounced) {
        light[*i] = Some(*lit + bounced);
    }
    let light = filled_in(light, side, 2);
    Some(BakedSurface {
        key: SurfaceKey::of(&surface.mesh, &surface.affine),
        resolution: unwrapped.resolution,
        texels_per_metre: unwrapped.texels_per_metre,
        light,
        shown: direct.shown.len(),
    })
}

/// The grid of light probes over `surfaces` (none without any), only where
/// they're in the Bake Bounds `bounds` if there are any (Unreal: the Volumetric
/// Lightmap fills the Lightmass Importance Volumes), as close as
/// [`BakeSettings::light_probe_spacing`] says, further apart where that would
/// make more than [`MOST_PROBES`]. It reaches half a spacing past them all round.
fn probe_grid(surfaces: &[SurfaceInput], bounds: &[Affine3A], settings: &BakeSettings) -> Option<ProbeGrid> {
    let (mut low, mut high) = (Vec3::INFINITY, Vec3::NEG_INFINITY);
    for surface in surfaces {
        let Some(bevy::render::mesh::VertexAttributeValues::Float32x3(positions)) = surface.mesh.attribute(Mesh::ATTRIBUTE_POSITION) else { continue };
        for p in positions {
            let at = surface.affine.transform_point3(Vec3::from(*p));
            (low, high) = (low.min(at), high.max(at));
        }
    }
    if !bounds.is_empty() {
        // The box all the Bake Bounds fill, as far as there's anything static.
        let (mut b_low, mut b_high) = (Vec3::INFINITY, Vec3::NEG_INFINITY);
        for bounds in bounds {
            for corner in 0..8u8 {
                let local = Vec3::new(f32::from(corner & 1), f32::from(corner >> 1 & 1), f32::from(corner >> 2 & 1)) - 0.5;
                let at = bounds.transform_point3(local);
                (b_low, b_high) = (b_low.min(at), b_high.max(at));
            }
        }
        (low, high) = (low.max(b_low), high.min(b_high));
        if low.cmpgt(high).any() {
            return None;
        }
    }
    if !low.is_finite() || !high.is_finite() {
        return None;
    }
    let mut spacing = settings.light_probe_spacing.max(0.1);
    let count = |spacing: f32| ((high - low) / spacing + 1.0).ceil().max(Vec3::ONE).as_uvec3();
    while count(spacing).max_element() > MOST_PROBES_ACROSS || count(spacing).as_vec3().element_product() > MOST_PROBES as f32 {
        spacing *= 1.25;
    }
    let count = count(spacing);
    let middle = (low + high) / 2.0;
    let corner = middle - count.as_vec3() * spacing / 2.0;
    Some(ProbeGrid { count, corner, spacing, light: Vec::new() })
}

/// The six ways a probe's light is kept for, in its order.
const WAYS: [Vec3; 6] = [Vec3::X, Vec3::NEG_X, Vec3::Y, Vec3::NEG_Y, Vec3::Z, Vec3::NEG_Z];

/// The light of each probe of `grid`, each way it faces: the light bounced off the
/// level, whatever Light groups it came from (as bounced light goes to
/// everything), and what `direct` gives there straight from the lamps. A probe
/// inside something takes its neighbours' light.
fn probe_light(mut grid: ProbeGrid, given: &GivenBack, around: &Around, direct: impl Fn(Vec3) -> [Vec3; 6] + Sync, progress: &BakeProgress) -> Option<ProbeGrid> {
    let points: Vec<(Vec3, Vec3)> = (0..grid.count.element_product() as usize).map(|i| (grid.at(i), Vec3::ZERO)).collect();
    let light_at = |at: Vec3| {
        let direct = direct(at);
        std::array::from_fn(|i| around.bounced(at, WAYS[i], given, None) + direct[i])
    };
    let lit = per_vertex(&points, |at, _| (!given.occluders.is_inside(at)).then(|| light_at(at)), progress)?;
    grid.light = filled_probes(lit, grid.count).into_iter().map(|light| light.map(rgb9e5)).collect();
    Some(grid)
}

/// The light straight from `lamps` (and a Baked `sun`) at a probe at `at`
/// facing each of the six [`WAYS`], as [`lamps_light`] gives a texel: each
/// lamp's light on a surface facing it times how much of the lamp is seen from
/// there (rays to points over it), then times how much each way faces it. Their
/// Light groups aren't asked: only lamps in group 1 alone are in the probes
/// ([`LightKey::of`]).
fn probe_direct(at: Vec3, lamps: &[&PixelLamp], sun: Option<&SunLamp>, occluders: &StaticOccluders, spread: &[Vec2], settings: &BakeSettings) -> [Vec3; 6] {
    let mut light = [Vec3::ZERO; 6];
    if let Some(sun) = sun {
        let starts = vec![at; spread.len().clamp(1, 4)];
        let seen = sun.seen_from(&starts, spread, occluders, 0.0);
        for (i, facing) in WAYS.iter().enumerate() {
            light[i] += sun.light * (seen * facing.dot(sun.to_sun).max(0.0));
        }
    }
    for lamp in lamps {
        let rays = (spread.len() / lamp.parts.len()).max(4.min(spread.len())).max(1);
        for (p, part) in lamp.parts.iter().enumerate() {
            let Some(way) = (*part - at).try_normalize() else { continue };
            let full = lamp.light_at(*part, at, way);
            if full == Vec3::ZERO {
                continue;
            }
            let seen = if lamp.shadows {
                let (lt, lb) = way.any_orthonormal_pair();
                let seen = (0..rays)
                    .filter(|r| {
                        let j = (r * lamp.parts.len() + p) % spread.len().max(1);
                        let over = spread.get(j).copied().unwrap_or_default() * lamp.radius;
                        let along = (j as f32 + 0.5) / spread.len().max(1) as f32 * 2.0 - 1.0;
                        let to = *part + lamp.along * along + lt * over.x + lb * over.y - at;
                        let length = to.length().max(1e-4);
                        !occluders.hit_within(at, to / length, length - settings.shadow_bias)
                    })
                    .count();
                seen as f32 / rays as f32
            } else {
                1.0
            };
            for (i, facing) in WAYS.iter().enumerate() {
                light[i] += full * (seen * facing.dot(way).max(0.0));
            }
        }
    }
    light
}

/// `light` with each probe that has none (inside something) given the average of
/// those beside it that have, again and again until every probe has some, or
/// none is left beside one that has.
fn filled_probes(mut light: Vec<Option<[Vec3; 6]>>, count: UVec3) -> Vec<[Vec3; 6]> {
    let index = |p: IVec3| (p.x + count.x as i32 * (p.y + count.y as i32 * p.z)) as usize;
    loop {
        let before = light.clone();
        let mut changed = false;
        for z in 0..count.z as i32 {
            for y in 0..count.y as i32 {
                for x in 0..count.x as i32 {
                    let here = IVec3::new(x, y, z);
                    if before[index(here)].is_some() {
                        continue;
                    }
                    let (mut sum, mut many) = ([Vec3::ZERO; 6], 0.0);
                    for step in [IVec3::X, IVec3::NEG_X, IVec3::Y, IVec3::NEG_Y, IVec3::Z, IVec3::NEG_Z] {
                        let there = here + step;
                        if there.cmplt(IVec3::ZERO).any() || there.cmpge(count.as_ivec3()).any() {
                            continue;
                        }
                        if let Some(value) = before[index(there)] {
                            sum = std::array::from_fn(|i| sum[i] + value[i]);
                            many += 1.0;
                        }
                    }
                    if many > 0.0 {
                        light[index(here)] = Some(sum.map(|v| v / many));
                        changed = true;
                    }
                }
            }
        }
        if !changed {
            return light.into_iter().map(Option::unwrap_or_default).collect();
        }
    }
}

/// The light at a surface at `origin` facing `normal` from `lights`, each times
/// how much of it is seen, with rays starting up to `size` around it; and the
/// same times each lamp's Bounce (all of the sun's), which is what the surface
/// gives back (before its colour).
fn lamps_light(origin: Vec3, normal: Vec3, lights: Lights, occluders: &StaticOccluders, spread: &[Vec2], size: f32, settings: &BakeSettings) -> (Vec3, Vec3) {
    let Lights { lamps, sun } = lights;
    let bias = settings.shadow_bias;
    let (t, b) = normal.any_orthonormal_pair();
    // Not past a wall it touches.
    let starts: Vec<Vec3> = spread
        .iter()
        .map(|p| {
            let offset = (t * p.x + b * p.y) * size;
            let length = offset.length();
            if length < 1e-6 || occluders.hit_within(origin, offset / length, length + bias) {
                origin
            } else {
                origin + offset
            }
        })
        .collect();
    let (mut light, mut back) = (Vec3::ZERO, Vec3::ZERO);
    if let Some(sun) = sun {
        let facing = normal.dot(sun.to_sun);
        if facing > 0.0 {
            let lit = sun.light * (facing * sun.seen_from(&starts, spread, occluders, bias));
            (light, back) = (lit, lit);
        }
    }
    for lamp in lamps {
        // A tube's parts share the rays.
        let rays = (starts.len() / lamp.parts.len()).max(4.min(starts.len()));
        for (p, part) in lamp.parts.iter().enumerate() {
            let unseen = lamp.light_at(*part, origin, normal);
            if unseen == Vec3::ZERO {
                continue;
            }
            let seen = if lamp.shadows {
                let (lt, lb) = (*part - origin).normalize_or(Vec3::Y).any_orthonormal_pair();
                let mut seen = 0;
                for r in 0..rays {
                    let i = (r * lamp.parts.len() + p) % starts.len();
                    // Spread over the lamp in another order than the starts, so the two don't line up.
                    let j = (i * 7 + 3) % spread.len();
                    let over = spread[j] * lamp.radius;
                    let along = (j as f32 + 0.5) / spread.len() as f32 * 2.0 - 1.0;
                    let source = *part + lamp.along * along + lt * over.x + lb * over.y;
                    let way = source - starts[i];
                    let length = way.length().max(1e-4);
                    if !occluders.hit_within(starts[i], way / length, length - bias) {
                        seen += 1;
                    }
                }
                unseen * (seen as f32 / rays as f32)
            } else {
                unseen
            };
            light += seen;
            back += seen * lamp.bounce;
        }
    }
    (light, back)
}

/// `light` with each empty texel beside a full one given their average, `passes`
/// times, so the texture's filtering at a piece's edge reads its own light.
fn filled_in(mut light: Vec<Option<Vec3>>, side: usize, passes: usize) -> Vec<Vec3> {
    for _ in 0..passes {
        let before = light.clone();
        for y in 0..side {
            for x in 0..side {
                if before[y * side + x].is_some() {
                    continue;
                }
                let (mut sum, mut count) = (Vec3::ZERO, 0.0);
                for (dx, dy) in [(-1, -1), (0, -1), (1, -1), (-1, 0), (1, 0), (-1, 1), (0, 1), (1, 1)] {
                    let (nx, ny) = (x as i64 + dx, y as i64 + dy);
                    if nx < 0 || ny < 0 || nx >= side as i64 || ny >= side as i64 {
                        continue;
                    }
                    if let Some(value) = before[ny as usize * side + nx as usize] {
                        (sum, count) = (sum + value, count + 1.0);
                    }
                }
                if count > 0.0 {
                    light[y * side + x] = Some(sum / count);
                }
            }
        }
    }
    light.into_iter().map(Option::unwrap_or_default).collect()
}

/// Texels round each object's square on a page, its edge's light carried out
/// into them: a linear sample at its edge reads its own light, never a
/// neighbour's.
pub(crate) const BORDER: u32 = 1;

/// The objects' squares on pages, the biggest first, as few pages as they fit
/// on, each with its [`BORDER`].
fn packed(mut baked: Vec<BakedSurface>, probes: Option<ProbeGrid>, mut lights: Vec<LightKey>) -> LightmapOutput {
    lights.sort_unstable();
    lights.dedup();
    baked.sort_by_key(|s| (std::cmp::Reverse(s.resolution), s.key));
    let cell = |s: &BakedSurface| s.resolution + 2 * BORDER;
    let area: u64 = baked.iter().map(|s| u64::from(cell(s)).pow(2)).sum();
    let biggest = baked.first().map_or(0, cell);
    // As small as holds them all, in steps (not the next power of two, which can
    // leave three quarters of it empty), else as big as a page can be.
    let least = ((area as f64).sqrt().ceil() as u32).max(biggest);
    let mut side = least.div_ceil(PAGE_STEP).saturating_mul(PAGE_STEP).clamp(LEAST_PAGE, MOST_PAGE);
    while side < MOST_PAGE && in_rows(baked.iter().map(|s| UVec2::splat(cell(s))), side).is_none() {
        side = (side + PAGE_STEP).min(MOST_PAGE);
    }
    let mut pages: Vec<Vec<usize>> = Vec::new();
    let mut placed = Vec::with_capacity(baked.len());
    for (i, surface) in baked.iter().enumerate() {
        let size = UVec2::splat(cell(surface));
        // On the last page if it fits, else on a new one.
        let fits = |members: &Vec<usize>| in_rows(members.iter().map(|m| UVec2::splat(cell(&baked[*m]))).chain([size]), side);
        let corner = UVec2::splat(BORDER) + match pages.last_mut() {
            Some(last) if fits(last).is_some() => {
                let corner = *fits(last).expect("fits").last().expect("one");
                last.push(i);
                corner
            }
            _ => {
                pages.push(vec![i]);
                UVec2::ZERO
            }
        };
        let at = Placed { page: pages.len() as u32 - 1, corner, resolution: surface.resolution, texels_per_metre: surface.texels_per_metre };
        placed.push((surface.key, at));
    }
    let mut pages: Vec<Page> = pages.iter().map(|_| Page { side, texels: vec![0; (side * side) as usize] }).collect();
    for (surface, (_, at)) in baked.iter().zip(&placed) {
        let page = &mut pages[at.page as usize];
        let (r, b) = (surface.resolution as i64, i64::from(BORDER));
        // Its border too, each the nearest texel of its square.
        for y in -b..r + b {
            for x in -b..r + b {
                let to = (at.corner.y as i64 + y) as usize * side as usize + (at.corner.x as i64 + x) as usize;
                let from = y.clamp(0, r - 1) as usize * r as usize + x.clamp(0, r - 1) as usize;
                page.texels[to] = rgb9e5(surface.light[from]);
            }
        }
    }
    let texels = baked.iter().map(|s| s.shown).sum();
    let places = placed.iter().flat_map(|(key, at)| {
        key.at.into_iter().map(u64::from).chain([key.shape, u64::from(at.page), u64::from(at.corner.x), u64::from(at.corner.y), u64::from(at.resolution), u64::from(at.texels_per_metre.to_bits())])
    });
    let probe_bits = probes.iter().flat_map(|g| {
        g.count.to_array().into_iter().chain(g.corner.to_array().map(f32::to_bits)).chain([g.spacing.to_bits()]).chain(g.light.iter().flatten().copied()).map(u64::from)
    });
    let light_bits = lights.iter().flat_map(|key| key.at.into_iter().map(u64::from).chain([key.shape]));
    let fingerprint = hash_of(pages.iter().flat_map(|p| p.texels.iter().map(|t| u64::from(*t))).chain(places.collect::<Vec<_>>()).chain(probe_bits).chain(light_bits));
    LightmapOutput { pages, placed, texels, probes, lights, lamps: Vec::new(), others: Vec::new(), looks: Vec::new(), sun: None, fingerprint }
}

/// The most light a texel can keep (Rgb9e5's).
const MOST_LIGHT: f32 = 511.0 / 512.0 * 65536.0;

/// Linear light in the graphics card's shared-exponent format (`Rgb9e5Ufloat`):
/// nine bits each for red, green and blue and five for the power of two they share.
pub(crate) fn rgb9e5(light: Vec3) -> u32 {
    let clamp = |c: f32| if c.is_nan() { 0.0 } else { c.clamp(0.0, MOST_LIGHT) };
    let (r, g, b) = (clamp(light.x), clamp(light.y), clamp(light.z));
    let most = r.max(g).max(b);
    let mut exponent = (most.log2().floor().max(-16.0) as i32) + 16;
    let whole = |c: f32, exponent: i32| (c / 2f32.powi(exponent - 24) + 0.5).floor() as u32;
    if whole(most, exponent) == 512 {
        exponent += 1;
    }
    let exponent = exponent.clamp(0, 31);
    whole(r, exponent) | whole(g, exponent) << 9 | whole(b, exponent) << 18 | (exponent as u32) << 27
}

/// The light in [`rgb9e5`] again.
#[cfg(test)]
pub(crate) fn from_rgb9e5(bits: u32) -> Vec3 {
    let scale = 2f32.powi((bits >> 27) as i32 - 24);
    Vec3::new((bits & 511) as f32, (bits >> 9 & 511) as f32, (bits >> 18 & 511) as f32) * scale
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn the_shader_takes_the_exposure_lightmaps_are_baked_through() {
        let shader = include_str!("../render/nos_vertex_lit.wgsl");
        let line = shader.lines().find_map(|l| l.strip_prefix("const BAKED_EXPOSURE: f32 = ")).unwrap();
        let number: f32 = line.trim_end_matches(';').parse().unwrap();
        assert!((number / baked_exposure() - 1.0).abs() < 1e-6, "{number} against {}", baked_exposure());
    }

    #[test]
    fn light_keeps_its_brightness_in_the_cards_format() {
        for light in [Vec3::ZERO, Vec3::new(0.25, 0.5, 1.0), Vec3::new(3.7, 0.01, 0.0), Vec3::splat(1000.0), Vec3::new(0.001, 0.002, 0.0005)] {
            let back = from_rgb9e5(rgb9e5(light));
            assert!((back - light).abs().max_element() <= light.max_element() / 256.0 + 1e-9, "{light} came back {back}");
        }
        assert_eq!(from_rgb9e5(rgb9e5(Vec3::new(f32::NAN, -1.0, 1e9))), Vec3::new(0.0, 0.0, MOST_LIGHT));
    }

    /// A light 2 m above a floor, lit per pixel as it would be in real time.
    #[test]
    fn a_texel_gets_what_the_same_light_gives_per_pixel() {
        let light = NosPointLight { color: Color::WHITE, intensity: 1.5, range: 8.0, mode: LightMobility::Baked, ..default() };
        let lamp = PixelLamp::new(&light, &GlobalTransform::from_xyz(0.0, 2.0, 0.0), &BakeSettings::default()).unwrap();
        // Bevy's, as `lighting.rs` says it: colour × (1 / π) × lumens / (4π) / distance², through the exposure.
        let lumens = lumens(1.5, 8.0);
        let smooth = |d: f32| (1.0 - (d * d / 64.0).powi(2)).powi(2);
        let below = lumens / (4.0 * PI) / PI / 4.0 * smooth(2.0) * baked_exposure();
        assert!((lamp.light_at(lamp.parts[0], Vec3::ZERO, Vec3::Y).x - below).abs() < 1e-5);
        // A third of the way out it's about ours, intensity × (2/3)²: what comes
        // back from the room is baked as bounced light ([`Around`]), not here.
        let third = lamp.light_at(lamp.parts[0], Vec3::new(0.0, 2.0 + 8.0 / 3.0, 0.0), Vec3::NEG_Y).x;
        let ours = 1.5 * (2.0f32 / 3.0).powi(2);
        assert!((third / ours - smooth(8.0 / 3.0)).abs() < 0.01, "{third} against {ours}");
        assert_eq!(lamp.light_at(lamp.parts[0], Vec3::new(9.0, 2.0, 0.0), Vec3::NEG_X), Vec3::ZERO, "past its reach");
        assert!(PixelLamp::new(&NosPointLight { mode: LightMobility::Dynamic, ..light.clone() }, &default(), &default()).is_none());
        // A spot's cone: none behind it, none past its edge.
        let spot = NosPointLight { angle: Some(30.0), ..light.clone() };
        let spot = PixelLamp::new(&spot, &GlobalTransform::from(Transform::from_xyz(0.0, 2.0, 0.0).looking_to(Vec3::NEG_Y, Vec3::Z)), &default()).unwrap();
        assert!(spot.light_at(spot.parts[0], Vec3::ZERO, Vec3::Y).x > 0.0);
        assert_eq!(spot.light_at(spot.parts[0], Vec3::new(3.0, 1.9, 0.0), Vec3::Y), Vec3::ZERO);
        // A tube is its row of lights, sharing its light.
        let tube = PixelLamp::new(&NosPointLight { length: 1.0, ..light }, &GlobalTransform::from_xyz(0.0, 2.0, 0.0), &default()).unwrap();
        assert_eq!(tube.parts.len(), tube_light_parts(1.0));
        assert!((tube.lumens * tube.parts.len() as f32 - lumens).abs() < 1.0);
    }

    fn floor_and_lamp(blocker: bool) -> LightmapInput {
        let settings = BakeSettings { lightmap_texels_per_metre: 8.0, bounce_samples: 32, ..default() };
        let mesh = |m: Mesh| Arc::new(m);
        let surface = |entity: u32, mesh: Arc<Mesh>, affine: Affine3A| SurfaceInput::for_test(Entity::from_raw(entity), mesh, affine);
        let mut surfaces = vec![surface(1, mesh(Plane3d::default().mesh().size(4.0, 4.0).build()), Affine3A::IDENTITY)];
        if blocker {
            surfaces.push(surface(2, mesh(Cuboid::from_size(Vec3::new(1.0, 0.1, 1.0)).mesh().build()), Affine3A::from_translation(Vec3::new(0.0, 1.0, 0.0))));
        }
        let light = NosPointLight { color: Color::WHITE, intensity: 1.0, range: 6.0, mode: LightMobility::Baked, ..default() };
        let lamps = vec![PixelLamp::new(&light, &GlobalTransform::from_xyz(0.0, 2.0, 0.0), &settings).unwrap()];
        LightmapInput { surfaces, shading: Vec::new(), lamps, sun: None, settings, bounds: Vec::new() }
    }

    /// A sun straight down onto [`floor_and_lamp`], of `mobility`, the lamp gone.
    fn under_the_sun(mobility: LightMobility) -> LightmapInput {
        let mut input = floor_and_lamp(true);
        input.lamps.clear();
        let env = NosEnvironment { sun_direction: Vec3::NEG_Y, sun_color: Color::WHITE, sun_intensity: 0.8, sun_mobility: mobility, ..default() };
        input.sun = SunLamp::new(&env);
        input
    }

    #[test]
    fn a_baked_sun_lights_and_shadows_what_stays_and_its_probes() {
        let output = bake_lightmaps(under_the_sun(LightMobility::Baked), &BakeProgress::new(0)).unwrap();
        let input = under_the_sun(LightMobility::Baked);
        let sun = input.sun.as_ref().unwrap();
        // As per pixel in real time: Bevy's sun on a matte surface facing it.
        assert!((sun.light - Vec3::splat(0.8)).abs().max_element() < 1e-4, "{}", sun.light);
        let open = floor_light(&output, &input, Vec3::new(1.8, 0.0, 1.8));
        assert!((open.x / sun.light.x - 1.0).abs() < 0.05, "{open} against {}", sun.light);
        let shaded = floor_light(&output, &input, Vec3::ZERO);
        assert!(shaded.x < open.x * 0.2, "in the board's shadow: {shaded}");
        // What bounces off the lit floor reaches the board's underside.
        let under = light_of(&output, &input, 1, Vec3::new(0.0, 0.95, 0.0));
        assert!(under.x > open.x * 0.002 && under.x < open.x * 0.5, "{under}");
        assert_eq!(output.sun, Some((sun.key, true)));
        // Both: on the lightmaps, its own light not in the probes (live on what moves);
        // Baked: its own light in them too, on a probe beside the board facing up,
        // none facing down (both have what bounces off the floor).
        let both = bake_lightmaps(under_the_sun(LightMobility::Both), &BakeProgress::new(0)).unwrap();
        assert!((floor_light(&both, &input, Vec3::new(1.8, 0.0, 1.8)) - open).abs().max_element() < open.x * 0.01);
        assert!(matches!(both.sun, Some((_, false))));
        let beside = Vec3::new(1.0, 0.525, 0.0);
        let probe = |output: &LightmapOutput, facing| output.probes.as_ref().unwrap().light_at(beside, facing).x;
        let own = probe(&output, Vec3::Y) - probe(&both, Vec3::Y);
        assert!((own / sun.light.x - 1.0).abs() < 0.3, "{own}");
        assert!((probe(&output, Vec3::NEG_Y) - probe(&both, Vec3::NEG_Y)).abs() < sun.light.x * 0.05);
        // Dynamic, moved by a time of day or giving no light: not baked.
        let env = NosEnvironment { sun_mobility: LightMobility::Baked, ..default() };
        assert!(SunLamp::new(&NosEnvironment { sun_mobility: LightMobility::Dynamic, ..env.clone() }).is_none());
        assert!(SunLamp::new(&NosEnvironment { sun_intensity: 0.0, ..env.clone() }).is_none());
        // Its key: the way to it and its look.
        let key = SunLamp::new(&env).unwrap().key;
        let turned = SunLamp::new(&NosEnvironment { sun_direction: Vec3::new(0.1, -1.0, 0.0), ..env.clone() }).unwrap().key;
        let brighter = SunLamp::new(&NosEnvironment { sun_intensity: 2.0, ..env.clone() }).unwrap().key;
        assert!(key.is(&key, 1e-4) && !key.is(&turned, 1e-4) && !key.is(&brighter, 1e-4));
        assert_eq!(bake_lightmaps(under_the_sun(LightMobility::Baked), &BakeProgress::new(0)).unwrap().fingerprint, output.fingerprint, "the same every time");
    }

    #[test]
    fn a_page_is_only_as_big_as_its_squares_need() {
        let surface = |resolution: u32| BakedSurface {
            key: SurfaceKey { at: [0; 12], shape: u64::from(resolution) },
            resolution,
            texels_per_metre: 8.0,
            light: vec![Vec3::ONE; (resolution * resolution) as usize],
            shown: 1,
        };
        // 302 across with its border: a page 320 across, not 512.
        let output = packed(vec![surface(300)], None, Vec::new());
        assert_eq!((output.pages.len(), output.pages[0].side), (1, 320));
        let small = packed(vec![surface(8)], None, Vec::new());
        assert_eq!(small.pages[0].side, LEAST_PAGE);
    }

    /// The floor's light under the lamp and 1.8 m out, from its lightmap.
    fn floor_light(output: &LightmapOutput, input: &LightmapInput, at: Vec3) -> Vec3 {
        light_of(output, input, 0, at)
    }

    /// The light of the texel of `input`'s surface `which` nearest `at`.
    fn light_of(output: &LightmapOutput, input: &LightmapInput, which: usize, at: Vec3) -> Vec3 {
        let floor = &input.surfaces[which];
        let key = SurfaceKey::of(&floor.mesh, &floor.affine);
        let (_, placed) = output.placed.iter().find(|(k, _)| *k == key).unwrap();
        let unwrapped = unwrap(&floor.mesh, floor.affine.to_scale_rotation_translation().0, placed.texels_per_metre).unwrap();
        let texels = texels_of(&floor.mesh, &unwrapped, &floor.affine);
        let r = placed.resolution as usize;
        let nearest = (0..texels.len()).filter(|i| texels[*i].is_some()).min_by(|a, b| {
            texels[*a].unwrap().at.distance(at).total_cmp(&texels[*b].unwrap().at.distance(at))
        }).unwrap();
        let page = &output.pages[placed.page as usize];
        let (x, y) = (placed.corner.x as usize + nearest % r, placed.corner.y as usize + nearest / r);
        from_rgb9e5(page.texels[y * page.side as usize + x])
    }

    #[test]
    fn a_floor_is_baked_with_a_soft_shadow_and_the_same_each_time() {
        let progress = || BakeProgress::new(0);
        let open = bake_lightmaps(floor_and_lamp(false), &progress()).unwrap();
        assert_eq!(open.placed.len(), 1);
        let input = floor_and_lamp(false);
        let under = floor_light(&open, &input, Vec3::ZERO);
        let lamp = &input.lamps[0];
        let expected = lamp.light_at(lamp.parts[0], Vec3::new(0.0, 0.02, 0.0), Vec3::Y);
        assert!((under - expected).abs().max_element() < expected.x * 0.05, "{under} against {expected}");

        let input = floor_and_lamp(true);
        let shaded = bake_lightmaps(floor_and_lamp(true), &progress()).unwrap();
        assert_eq!(shaded.placed.len(), 2, "the board has one too");
        let [dark, edge, lit] = [0.0, 1.0, 1.8].map(|x| floor_light(&shaded, &input, Vec3::new(x, 0.0, 0.0)));
        let lit_open = floor_light(&open, &floor_and_lamp(false), Vec3::new(1.8, 0.0, 0.0));
        assert!(dark.x < under.x * 0.05, "in the board's shadow: {dark}");
        assert!(edge.x > dark.x && edge.x < lit.x, "a soft edge: {dark} {edge} {lit}");
        assert!((lit - lit_open).abs().max_element() < lit_open.x * 0.05, "the same out of its shadow: {lit} {lit_open}");

        let again = bake_lightmaps(floor_and_lamp(true), &progress()).unwrap();
        assert_eq!(again.fingerprint, shaded.fingerprint, "the same light every time");
        assert_ne!(again.fingerprint, open.fingerprint);
        let mut turned = floor_and_lamp(true);
        turned.surfaces.reverse();
        assert_eq!(bake_lightmaps(turned, &progress()).unwrap().fingerprint, shaded.fingerprint, "whatever the order things were found in");
    }

    #[test]
    fn the_far_side_of_a_slab_gets_only_light_bounced_off_the_floor() {
        // The board's top faces the lamp; its underside, as a roof's top from a
        // room's lamp, is behind it: what reaches it comes back off the floor.
        let underneath = |change: &dyn Fn(&mut LightmapInput)| {
            let mut input = floor_and_lamp(true);
            change(&mut input);
            let output = bake_lightmaps(input, &BakeProgress::new(0)).unwrap();
            let input = floor_and_lamp(true);
            (light_of(&output, &input, 1, Vec3::new(0.0, 1.05, 0.0)), light_of(&output, &input, 1, Vec3::new(0.0, 0.95, 0.0)))
        };
        let (top, under) = underneath(&|_| {});
        assert!(top.x > 0.1 && under.x > top.x * 0.002 && under.x < top.x * 0.5, "{top} over {under}");
        let (_, none) = underneath(&|input| input.settings.bounce_samples = 0);
        assert!(none.x < top.x * 0.001, "no bounce, no light there: {none}");
        let (_, unbounced) = underneath(&|input| input.lamps[0].bounce = 0.0);
        assert!(unbounced.x < top.x * 0.001, "a light with no Bounce gives none back: {unbounced}");
        let (_, twice) = underneath(&|input| input.lamps[0].bounce = 2.0);
        assert!((twice.x / under.x - 2.0).abs() < 0.05, "twice the Bounce, twice back: {twice} against {under}");
        // Close to the floor, less of it reaches: as the vertex bake's ambient
        // occlusion, Lightmass's on its indirect light.
        let (_, open) = underneath(&|input| input.settings.ao_strength = 0.0);
        assert!(open.x > under.x * 1.2, "{open} against {under}");
        // A spot's light comes back too (less: most of its cone falls in the
        // board's shadow).
        let (_, spot) = underneath(&|input| {
            let light = NosPointLight { color: Color::WHITE, intensity: 1.0, range: 6.0, angle: Some(60.0), mode: LightMobility::Baked, ..default() };
            let down = GlobalTransform::from(Transform::from_xyz(0.0, 2.0, 0.0).looking_to(Vec3::NEG_Y, Vec3::Z));
            input.lamps = vec![PixelLamp::new(&light, &down, &input.settings).unwrap()];
        });
        assert!(spot.x > under.x * 0.01, "{spot} against {under}");
    }

    /// The grid's probe nearest `at`.
    fn probe_near(grid: &ProbeGrid, at: Vec3) -> usize {
        (0..grid.light.len()).min_by(|a, b| grid.at(*a).distance(at).total_cmp(&grid.at(*b).distance(at))).unwrap()
    }

    #[test]
    fn light_probes_have_what_bounces_off_the_level() {
        let grid = |change: &dyn Fn(&mut LightmapInput)| {
            let mut input = floor_and_lamp(true);
            // A Both light: its own light stays live on what moves.
            input.lamps[0].key = None;
            change(&mut input);
            bake_lightmaps(input, &BakeProgress::new(0)).unwrap().probes.unwrap()
        };
        let probes = grid(&|_| {});
        // Over the floor and the board, half a metre past them all round.
        assert_eq!((probes.count, probes.spacing), (UVec3::new(5, 3, 5), 1.0));
        assert!((probes.corner - Vec3::new(-2.5, 0.525 - 1.5, -2.5)).length() < 1e-4, "{}", probes.corner);
        assert_eq!(probes.light.len(), 75);
        // Beside the board, facing down: what the lit floor gives back.
        let beside = Vec3::new(1.0, 0.525, 0.0);
        assert!((probes.at(probe_near(&probes, beside)) - beside).length() < 1e-4);
        let down = probes.light_at(beside, Vec3::NEG_Y);
        let floor = floor_and_lamp(false).lamps[0].light_at(Vec3::new(0.0, 2.0, 0.0), Vec3::new(1.0, 0.0, 0.0), Vec3::Y);
        assert!(down.x > floor.x * 0.1 && down.x < floor.x, "{down} over a floor lit {floor}");
        // Facing up, only the board's underside (the lamp's own light stays live
        // on what moves): less.
        let up = probes.light_at(beside, Vec3::Y);
        assert!(up.x < down.x * 0.5, "{up} against {down}");
        // A light's Bounce, as on the lightmaps.
        let twice = grid(&|input| input.lamps[0].bounce = 2.0).light_at(beside, Vec3::NEG_Y);
        assert!((twice.x / down.x - 2.0).abs() < 0.05, "{twice} against {down}");
        assert_eq!(grid(&|input| input.lamps[0].bounce = 0.0).light_at(beside, Vec3::NEG_Y), Vec3::ZERO);
        // Under the floor is inside: as the probe above it.
        let below = probe_near(&probes, Vec3::new(1.0, -0.475, 0.0));
        assert_eq!(probes.light[below], probes.light[probe_near(&probes, beside)]);
        // Nothing static, no probes.
        let empty = LightmapInput { surfaces: Vec::new(), ..floor_and_lamp(false) };
        assert!(bake_lightmaps(empty, &BakeProgress::new(0)).unwrap().probes.is_none());
    }

    #[test]
    fn light_probes_have_a_baked_lights_own_light_and_name_it() {
        let output = bake_lightmaps(floor_and_lamp(true), &BakeProgress::new(0)).unwrap();
        let probes = output.probes.as_ref().unwrap();
        let lamp = &floor_and_lamp(false).lamps[0];
        assert_eq!(output.lights, vec![lamp.key.unwrap()], "the light whose light they hold");
        // Beside the board, facing up: the lamp's own light, as a surface there
        // gets it (seen from there), and not what it is facing down.
        let beside = Vec3::new(1.0, 0.525, 0.0);
        let up = probes.light_at(beside, Vec3::Y);
        let lamp_at = Vec3::new(0.0, 2.0, 0.0);
        let own = lamp.light_at(lamp_at, beside, Vec3::Y);
        assert!(up.x > own.x * 0.9 && up.x < own.x * 1.3, "{up} against {own} (and a little bounced)");
        let down = probes.light_at(beside, Vec3::NEG_Y);
        assert!(down.x < own.x * 0.5, "{down}");
        // Under the board, its shadow: less.
        let under = probes.light_at(Vec3::new(0.0, 0.525, 0.0), Vec3::Y);
        assert!(under.x < up.x * 0.5, "{under} in the board's shadow against {up}");
        // A Both light's own light isn't in them, nor is it named.
        let mut both = floor_and_lamp(true);
        both.lamps[0].key = None;
        let output = bake_lightmaps(both, &BakeProgress::new(0)).unwrap();
        assert!(output.lights.is_empty());
        assert!(output.probes.unwrap().light_at(beside, Vec3::Y).x < own.x * 0.3);
        // The key: a Baked light in group 1 alone; another place or shape isn't it.
        let light = NosPointLight { mode: LightMobility::Baked, ..default() };
        let at = GlobalTransform::from_xyz(0.0, 2.0, 0.0);
        assert!(LightKey::of(&NosPointLight { mode: LightMobility::Both, ..light.clone() }, &at).is_none());
        assert!(LightKey::of(&NosPointLight { groups: LightGroups::new(true, true, false), ..light.clone() }, &at).is_none());
        let key = LightKey::of(&light, &at).unwrap();
        assert_ne!(LightKey::of(&light, &GlobalTransform::from_xyz(0.0, 2.1, 0.0)), Some(key));
        assert_ne!(LightKey::of(&NosPointLight { length: 1.0, ..light.clone() }, &at).unwrap().shape, key.shape);
        assert_ne!(LightKey::of(&NosPointLight { angle: Some(30.0), ..light.clone() }, &at).unwrap().shape, key.shape);
        assert_eq!(LightKey::of(&NosPointLight { intensity: 9.0, ..light }, &at), Some(key), "its brightness isn't its shape");
    }

    #[test]
    fn a_big_level_has_its_probes_further_apart() {
        let mut input = floor_and_lamp(false);
        input.surfaces[0].affine = Affine3A::from_scale(Vec3::new(100.0, 1.0, 100.0));
        input.surfaces.push(SurfaceInput::for_test(Entity::from_raw(9), Arc::new(Cuboid::from_size(Vec3::ONE).mesh().build()), Affine3A::from_translation(Vec3::Y * 30.0)));
        let grid = probe_grid(&input.surfaces, &[], &input.settings).unwrap();
        assert!(grid.count.element_product() <= MOST_PROBES && grid.spacing > 1.0, "{} at {}", grid.count, grid.spacing);
        assert!(grid.size().cmpge(Vec3::new(400.0, 30.5, 400.0)).all(), "covers it: {}", grid.size());
    }

    #[test]
    fn a_probe_inside_takes_the_light_of_those_beside_it() {
        let light = |v: f32| Some([Vec3::splat(v); 6]);
        let filled = filled_probes(vec![light(1.0), None, light(3.0), None, None, None], UVec3::new(3, 2, 1));
        assert_eq!(filled[1], [Vec3::splat(2.0); 6]);
        assert_eq!(filled[3], [Vec3::splat(1.0); 6]);
        assert_eq!(filled[4], [Vec3::splat(2.0); 6], "from one filled before");
        assert_eq!(filled_probes(vec![None, None], UVec3::new(2, 1, 1)), vec![[Vec3::ZERO; 6]; 2], "none to take from");
    }

    #[test]
    fn a_light_lights_only_its_groups_and_unlit_things_get_none() {
        let mut input = floor_and_lamp(true);
        input.lamps[0].groups = LightGroups::new(false, true, false);
        let output = bake_lightmaps(input, &BakeProgress::new(0)).unwrap();
        assert_eq!(floor_light(&output, &floor_and_lamp(false), Vec3::new(1.8, 0.0, 0.0)), Vec3::ZERO);
        let mut input = floor_and_lamp(true);
        input.surfaces[1].lit = false;
        assert_eq!(bake_lightmaps(input, &BakeProgress::new(0)).unwrap().placed.len(), 1, "only the floor");
    }

    #[test]
    fn empty_texels_beside_full_ones_take_their_light() {
        let light = vec![None, Some(Vec3::ONE), None, None, None, None, None, None, Some(Vec3::splat(3.0))];
        let filled = filled_in(light, 3, 1);
        assert_eq!(filled[0], Vec3::ONE);
        assert_eq!(filled[4], Vec3::splat(2.0));
        assert_eq!(filled[8], Vec3::splat(3.0));
        assert_eq!(filled[6], Vec3::ZERO, "nothing beside it");
    }

    #[test]
    fn squares_go_on_as_few_pages_as_they_fit() {
        let surface = |resolution: u32, shape: u64| BakedSurface {
            key: SurfaceKey { at: [0; 12], shape },
            resolution,
            texels_per_metre: 8.0,
            light: vec![Vec3::ONE; (resolution * resolution) as usize],
            shown: 1,
        };
        let output = packed(vec![surface(64, 1), surface(128, 2), surface(64, 3)], None, Vec::new());
        assert_eq!(output.pages.len(), 1);
        assert_eq!(output.pages[0].side, 256);
        let corners: Vec<UVec2> = output.placed.iter().map(|(_, p)| p.corner).collect();
        // Each with a texel's border round it.
        assert_eq!(corners, [UVec2::ONE, UVec2::new(131, 1), UVec2::new(1, 131)], "the biggest first");
        let many = packed((0..6).map(|i| surface(super::super::MOST_RESOLUTION, i)).collect(), None, Vec::new());
        assert_eq!((many.pages.len(), many.pages[0].side), (2, MOST_PAGE), "four of the biggest on a page");
    }

    #[test]
    fn each_square_has_a_border_of_its_own_edges_light() {
        // Two squares side by side, one dark and one bright: what's just past an
        // edge is that square's own light, so a linear sample there never takes
        // the other's.
        let surface = |shape: u64, light: f32| BakedSurface {
            key: SurfaceKey { at: [0; 12], shape },
            resolution: 8,
            texels_per_metre: 8.0,
            light: (0..64).map(|i| Vec3::splat(light + (i % 8) as f32 * 0.01)).collect(),
            shown: 64,
        };
        let output = packed(vec![surface(1, 0.1), surface(2, 4.0)], None, Vec::new());
        let page = &output.pages[0];
        let texel = |x: u32, y: u32| from_rgb9e5(page.texels[(y * page.side + x) as usize]);
        for (key, at) in &output.placed {
            let inside = |dx: u32, dy: u32| texel(at.corner.x + dx, at.corner.y + dy);
            let base = if key.shape == 1 { 0.1 } else { 4.0 };
            // Left of the square: its first column; right: its last.
            assert!((texel(at.corner.x - 1, at.corner.y + 3) - inside(0, 3)).abs().max_element() < base * 0.01);
            assert!((texel(at.corner.x + 8, at.corner.y + 3) - inside(7, 3)).abs().max_element() < base * 0.01);
            assert!((texel(at.corner.x + 8, at.corner.y + 8) - inside(7, 7)).abs().max_element() < base * 0.01, "a corner's too");
            assert!((texel(at.corner.x + 3, at.corner.y - 1) - inside(3, 0)).abs().max_element() < base * 0.01);
        }
        let (a, b) = (output.placed[0].1.corner, output.placed[1].1.corner);
        assert!(a.x.abs_diff(b.x) >= 8 + 2 * BORDER || a.y.abs_diff(b.y) >= 8 + 2 * BORDER, "{a} {b}: apart by both borders");
    }

    #[test]
    fn bake_bounds_keep_the_probes_and_the_bounce_to_them() {
        // A floor 40 m across with the lamp's board in its middle; Bake Bounds 6 m
        // across around the board.
        let wide = |bounds: Vec<Affine3A>| {
            let mut input = floor_and_lamp(true);
            input.surfaces[0].affine = Affine3A::from_scale(Vec3::new(10.0, 1.0, 10.0));
            input.settings.lightmap_texels_per_metre = 2.0;
            input.bounds = bounds;
            input
        };
        let everywhere = bake_lightmaps(wide(Vec::new()), &BakeProgress::new(0)).unwrap();
        let around = Affine3A::from_scale_rotation_translation(Vec3::new(6.0, 4.0, 6.0), Quat::IDENTITY, Vec3::new(0.0, 1.0, 0.0));
        let kept = bake_lightmaps(wide(vec![around]), &BakeProgress::new(0)).unwrap();
        let (all, few) = (everywhere.probes.as_ref().unwrap(), kept.probes.as_ref().unwrap());
        assert!(all.size().x >= 40.0 && few.size().x <= 7.0 && few.size().x >= 6.0, "{} against {}", all.size(), few.size());
        assert!(few.light.len() * 10 < all.light.len(), "{} against {}", few.light.len(), all.light.len());
        // The board's underside is in them: its bounce as before.
        let input = wide(Vec::new());
        let under = |output: &LightmapOutput| light_of(output, &input, 1, Vec3::new(0.0, 0.95, 0.0));
        assert!((under(&kept) - under(&everywhere)).abs().max_element() <= under(&everywhere).x * 0.05);
        // Out of them, only its direct light: none bounces to it.
        let elsewhere = Affine3A::from_scale_rotation_translation(Vec3::splat(4.0), Quat::IDENTITY, Vec3::new(12.0, 0.5, 12.0));
        let away = bake_lightmaps(wide(vec![elsewhere]), &BakeProgress::new(0)).unwrap();
        assert!(under(&away).x < under(&everywhere).x * 0.01, "{} against {}", under(&away), under(&everywhere));
        assert!(away.probes.unwrap().size().x <= 5.0);
        // Bounds where nothing is: no probes.
        let empty = Affine3A::from_translation(Vec3::new(100.0, 0.0, 0.0));
        assert!(bake_lightmaps(wide(vec![empty]), &BakeProgress::new(0)).unwrap().probes.is_none());
        assert!(in_box(&around.inverse(), Vec3::new(2.9, 2.9, -2.9)) && !in_box(&around.inverse(), Vec3::new(3.1, 1.0, 0.0)));
    }

    #[test]
    fn a_bake_says_what_it_took_and_how_its_lights_looked() {
        let output = bake_lightmaps(floor_and_lamp(true), &BakeProgress::new(0)).unwrap();
        let lamp = &floor_and_lamp(true).lamps[0];
        assert_eq!(output.lamps, vec![lamp.id]);
        assert!(output.others.is_empty(), "both lightmapped");
        let mut unlit = floor_and_lamp(true);
        unlit.surfaces[1].lit = false;
        let board = SurfaceKey::of(&unlit.surfaces[1].mesh, &unlit.surfaces[1].affine);
        assert_eq!(bake_lightmaps(unlit, &BakeProgress::new(0)).unwrap().others, vec![board], "taken, with no lightmap");
        // Its look: what changes its light, not where it is.
        let light = NosPointLight { mode: LightMobility::Baked, ..default() };
        let look = LightKey::look_of(&light);
        for other in [
            NosPointLight { intensity: 2.0, ..light.clone() },
            NosPointLight { range: 3.0, ..light.clone() },
            NosPointLight { color: Color::srgb(1.0, 0.5, 0.5), ..light.clone() },
            NosPointLight { bounce: 0.5, ..light.clone() },
            NosPointLight { mode: LightMobility::Both, ..light.clone() },
            NosPointLight { shadows: !light.shadows, ..light.clone() },
        ] {
            assert_ne!(LightKey::look_of(&other), look, "{other:?}");
        }
        assert_eq!(LightKey::look_of(&NosPointLight { length: 2.0, ..light }), look, "a tube's length is its shape");
    }

    #[test]
    fn an_object_of_its_own_resolution_has_as_many_texels() {
        let mut input = floor_and_lamp(false);
        let normal = bake_lightmaps(floor_and_lamp(false), &BakeProgress::new(0)).unwrap().placed[0].1;
        input.surfaces[0].lightmap_texels = Some(32.0);
        let finer = bake_lightmaps(input, &BakeProgress::new(0)).unwrap().placed[0].1;
        assert_eq!((normal.texels_per_metre, finer.texels_per_metre), (8.0, 32.0));
        assert!(finer.resolution >= normal.resolution * 3, "{} against {}", finer.resolution, normal.resolution);
    }
}
