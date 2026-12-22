//! Works out a level's lightmaps: the light of its Baked lights on each texel of
//! each static object, with soft shadows, packed on as few textures as it takes.
//!
//! A texel gets what the same light lit per pixel in real time gives a matte
//! surface there (Bevy's light, its falloff, a spot's cone, a tube as its row of
//! lights, Fades evenly with its Fade curve, and the share bounced back from the
//! room, [`lighting::BOUNCED_LIGHT`]), times how much of the lamp it sees: rays
//! from around the texel to points over the lamp (its Bulb size, or the bake's
//! [`BakeSettings::light_radius`]), as the vertex bake's. Only static objects
//! stop light ([`StaticOccluders`]), as in the vertex bake.
//!
//! The light is kept as it is after the cameras' usual exposure (as the engine's
//! own light numbers are), so the per-pixel shader multiplies it by the view's
//! exposure over that ([`BAKED_EXPOSURE`]).

use std::f32::consts::PI;

use bevy::{math::Affine3A, prelude::*};

use super::unwrap::{in_rows, texels_of, unwrap, Texel, Unwrapped};
use crate::{
    bake::{bits_of, disc, hash_of, per_vertex, shape_of, BakeProgress, BakeSettings, Shading, StaticOccluders, SurfaceInput},
    render::{
        lighting::{bounced_light, even_fade, lumens, tube_light_part_offset, tube_light_parts},
        light_groups::LightGroups,
        linear_rgb, LightMobility, NosPointLight, FADE_CURVE,
    },
};

/// The cameras' usual exposure: what the light in a lightmap has been through.
pub(crate) fn baked_exposure() -> f32 {
    bevy::render::camera::Exposure::default().exposure()
}

/// The smallest page lightmaps are packed on, in texels across.
const LEAST_PAGE: u32 = 256;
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
    bounce: f32,
    shadows: bool,
    /// How far from its middle the rays end, over the lamp.
    radius: f32,
    pub(crate) groups: LightGroups,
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
        })
    }

    /// Something to sort by: the same lamps in the same order, however they were loaded.
    fn order(&self) -> Vec<u32> {
        let mut key: Vec<u32> = self.parts.iter().flat_map(|p| p.to_array()).chain(self.along.to_array()).chain(self.colour.to_array()).map(f32::to_bits).collect();
        key.extend([self.lumens, self.range, self.curve, self.bounce, self.radius].map(f32::to_bits));
        key.extend([u32::from(self.fades_evenly), u32::from(self.shadows), self.groups.other_than_usual()]);
        key
    }

    /// The light one part at `part` gives a matte surface at `at` facing `normal`
    /// if nothing is in the way, as lit per pixel: through the usual exposure, to
    /// be multiplied by the surface's colour. What it gives back from the room
    /// comes too, for a point light.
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
        let direct = candela / PI * falloff * facing * even * cone * baked_exposure();
        // As `bounced_from` in `nos_vertex_lit.wgsl`: a point light's only.
        let bounced = if self.spot.is_none() {
            let curve = if self.fades_evenly && self.curve != FADE_CURVE { (1.0 - distance / self.range).max(1e-4).powf(self.curve - FADE_CURVE) } else { 1.0 };
            bounced_light(self.lumens, self.range, distance) * curve * self.bounce
        } else {
            0.0
        };
        self.colour * (direct + bounced)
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
    pub settings: BakeSettings,
}

impl LightmapInput {
    /// The same level, the same order, the same light ([`crate::bake`]'s reasons).
    fn put_in_order(&mut self) {
        self.surfaces.sort_by_cached_key(|s| (bits_of(&s.affine), shape_of(&s.mesh), s.blocks, s.lit, s.groups));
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
    /// Of every page's texels and where each object is: the same light, the same number.
    pub fingerprint: u64,
}

/// Bakes `input`'s lightmaps, on this thread and the compute pool. `None` if the
/// bake was dropped first.
pub(crate) fn bake_lightmaps(mut input: LightmapInput, progress: &BakeProgress) -> Option<LightmapOutput> {
    input.put_in_order();
    let settings = &input.settings;
    let objects = input.surfaces.iter().map(|s| (&*s.mesh, s.affine, s.blocks));
    let shading = input.shading.iter().map(|(copy, mesh, affine)| (*copy, &**mesh, *affine));
    let occluders = StaticOccluders::with_blockers(objects, shading);
    let spread = disc(settings.shadow_samples.max(1));
    // Each lit object's UVs first: their texels are what's counted.
    let mut unwrapped = Vec::new();
    let mut not_own = 0;
    for surface in input.surfaces.iter().filter(|s| s.lit) {
        let scale = surface.affine.to_scale_rotation_translation().0;
        match unwrap(&surface.mesh, scale, settings.lightmap_texels_per_metre) {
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
    progress.set_total(unwrapped.iter().map(|(_, u)| (u.resolution * u.resolution) as usize).sum());
    let mut baked = Vec::new();
    for (surface, unwrapped) in &unwrapped {
        let lamps: Vec<&PixelLamp> = input.lamps.iter().filter(|lamp| lamp.groups.shares(surface.groups)).collect();
        let light = surface_light(surface, unwrapped, &lamps, &occluders, &spread, settings, progress)?;
        baked.push(light);
    }
    Some(packed(baked))
}

/// The light of one object's texels, its empty ones filled from beside them.
fn surface_light(
    surface: &SurfaceInput,
    unwrapped: &Unwrapped,
    lamps: &[&PixelLamp],
    occluders: &StaticOccluders,
    spread: &[Vec2],
    settings: &BakeSettings,
    progress: &BakeProgress,
) -> Option<BakedSurface> {
    let texels = texels_of(&surface.mesh, unwrapped, &surface.affine);
    let side = unwrapped.resolution as usize;
    progress.done.fetch_add(texels.iter().filter(|t| t.is_none()).count(), std::sync::atomic::Ordering::Relaxed);
    let shown: Vec<(usize, Texel)> = texels.iter().enumerate().filter_map(|(i, t)| Some((i, (*t)?))).collect();
    let bias = settings.shadow_bias;
    // Where rays start: around the texel, about as far as it is wide.
    let texel_size = if unwrapped.own() {
        // Its own UVs: as wide as the object's square over its texels, about.
        let (low, high) = shown.iter().fold((Vec3::INFINITY, Vec3::NEG_INFINITY), |(l, h), (_, t)| (l.min(t.at), h.max(t.at)));
        ((high - low).max_element() / side as f32).max(0.01)
    } else {
        1.0 / unwrapped.texels_per_metre
    };
    let points: Vec<(Vec3, Vec3)> = shown.iter().map(|(_, t)| (t.at + t.normal * bias, t.normal)).collect();
    let lit = per_vertex(&points, |origin, normal| texel_light(origin, normal, lamps, occluders, spread, texel_size, settings), progress)?;
    let mut light = vec![None; side * side];
    for ((i, _), value) in shown.iter().zip(lit) {
        light[*i] = Some(value);
    }
    let light = filled_in(light, side, 2);
    Some(BakedSurface {
        key: SurfaceKey::of(&surface.mesh, &surface.affine),
        resolution: unwrapped.resolution,
        texels_per_metre: unwrapped.texels_per_metre,
        light,
        shown: shown.len(),
    })
}

/// The light at a texel at `origin` facing `normal` from `lamps`, each times how
/// much of it is seen.
fn texel_light(origin: Vec3, normal: Vec3, lamps: &[&PixelLamp], occluders: &StaticOccluders, spread: &[Vec2], texel_size: f32, settings: &BakeSettings) -> Vec3 {
    let bias = settings.shadow_bias;
    let (t, b) = normal.any_orthonormal_pair();
    // Not past a wall it touches.
    let starts: Vec<Vec3> = spread
        .iter()
        .map(|p| {
            let offset = (t * p.x + b * p.y) * texel_size;
            let length = offset.length();
            if length < 1e-6 || occluders.hit_within(origin, offset / length, length + bias) {
                origin
            } else {
                origin + offset
            }
        })
        .collect();
    let mut light = Vec3::ZERO;
    for lamp in lamps {
        // A tube's parts share the rays.
        let rays = (starts.len() / lamp.parts.len()).max(4.min(starts.len()));
        for (p, part) in lamp.parts.iter().enumerate() {
            let unseen = lamp.light_at(*part, origin, normal);
            if unseen == Vec3::ZERO {
                continue;
            }
            if !lamp.shadows {
                light += unseen;
                continue;
            }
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
            light += unseen * (seen as f32 / rays as f32);
        }
    }
    light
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

/// The objects' squares on pages, the biggest first, as few pages as they fit on.
fn packed(mut baked: Vec<BakedSurface>) -> LightmapOutput {
    baked.sort_by_key(|s| (std::cmp::Reverse(s.resolution), s.key));
    let area: u64 = baked.iter().map(|s| u64::from(s.resolution).pow(2)).sum();
    let biggest = baked.first().map_or(0, |s| s.resolution);
    let side = ((area as f64 * 1.1).sqrt().ceil() as u32).max(biggest).next_power_of_two().clamp(LEAST_PAGE, MOST_PAGE);
    let mut pages: Vec<Vec<usize>> = Vec::new();
    let mut placed = Vec::with_capacity(baked.len());
    for (i, surface) in baked.iter().enumerate() {
        let size = UVec2::splat(surface.resolution);
        // On the last page if it fits, else on a new one.
        let fits = |members: &Vec<usize>| in_rows(members.iter().map(|m| UVec2::splat(baked[*m].resolution)).chain([size]), side);
        let corner = match pages.last_mut() {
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
        let r = surface.resolution as usize;
        for y in 0..r {
            for x in 0..r {
                let to = (at.corner.y as usize + y) * side as usize + at.corner.x as usize + x;
                page.texels[to] = rgb9e5(surface.light[y * r + x]);
            }
        }
    }
    let texels = baked.iter().map(|s| s.shown).sum();
    let places = placed.iter().flat_map(|(key, at)| {
        key.at.into_iter().map(u64::from).chain([key.shape, u64::from(at.page), u64::from(at.corner.x), u64::from(at.corner.y), u64::from(at.resolution), u64::from(at.texels_per_metre.to_bits())])
    });
    let fingerprint = hash_of(pages.iter().flat_map(|p| p.texels.iter().map(|t| u64::from(*t))).chain(places.collect::<Vec<_>>()));
    LightmapOutput { pages, placed, texels, fingerprint }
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
    use crate::render::lighting;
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
        let below = lumens / (4.0 * PI) / PI / 4.0 * smooth(2.0) * baked_exposure() + bounced_light(lumens, 8.0, 2.0);
        assert!((lamp.light_at(lamp.parts[0], Vec3::ZERO, Vec3::Y).x - below).abs() < 1e-5);
        // A third of the way out it's about ours: intensity × (2/3)².
        // A third of the way out it's about ours, intensity × (2/3)², and a fifth of
        // that back from the room.
        let third = lamp.light_at(lamp.parts[0], Vec3::new(0.0, 2.0 + 8.0 / 3.0, 0.0), Vec3::NEG_Y).x;
        let ours = 1.5 * (2.0f32 / 3.0).powi(2);
        assert!((third / ours - smooth(8.0 / 3.0) - lighting::BOUNCED_LIGHT).abs() < 0.01, "{third} against {ours}");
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
        let settings = BakeSettings { lightmap_texels_per_metre: 8.0, ..default() };
        let mesh = |m: Mesh| Arc::new(m);
        let surface = |entity: u32, mesh: Arc<Mesh>, affine: Affine3A| SurfaceInput::for_test(Entity::from_raw(entity), mesh, affine);
        let mut surfaces = vec![surface(1, mesh(Plane3d::default().mesh().size(4.0, 4.0).build()), Affine3A::IDENTITY)];
        if blocker {
            surfaces.push(surface(2, mesh(Cuboid::from_size(Vec3::new(1.0, 0.1, 1.0)).mesh().build()), Affine3A::from_translation(Vec3::new(0.0, 1.0, 0.0))));
        }
        let light = NosPointLight { color: Color::WHITE, intensity: 1.0, range: 6.0, mode: LightMobility::Baked, ..default() };
        let lamps = vec![PixelLamp::new(&light, &GlobalTransform::from_xyz(0.0, 2.0, 0.0), &settings).unwrap()];
        LightmapInput { surfaces, shading: Vec::new(), lamps, settings }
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
        let unwrapped = unwrap(&floor.mesh, Vec3::ONE, placed.texels_per_metre).unwrap();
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
    fn the_far_side_of_a_slab_stays_dark() {
        // The board's top faces the lamp; its underside, as a roof's top from a
        // room's lamp, is behind it.
        let input = floor_and_lamp(true);
        let output = bake_lightmaps(floor_and_lamp(true), &BakeProgress::new(0)).unwrap();
        let top = light_of(&output, &input, 1, Vec3::new(0.0, 1.05, 0.0));
        let under = light_of(&output, &input, 1, Vec3::new(0.0, 0.95, 0.0));
        assert!(top.x > 0.1 && under.x < top.x * 0.01, "{top} over {under}");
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
        let output = packed(vec![surface(64, 1), surface(128, 2), surface(64, 3)]);
        assert_eq!(output.pages.len(), 1);
        assert_eq!(output.pages[0].side, 256);
        let corners: Vec<UVec2> = output.placed.iter().map(|(_, p)| p.corner).collect();
        assert_eq!(corners, [UVec2::ZERO, UVec2::new(128, 0), UVec2::new(192, 0)], "the biggest first");
        let many = packed((0..6).map(|i| surface(1024, i)).collect());
        assert_eq!((many.pages.len(), many.pages[0].side), (2, MOST_PAGE));
    }
}
