// Volumetric fog's first step (see `volumetric_fog.rs`): how much light arrives
// in each cell of the fog and goes on towards the eye, from the same real-time
// lights, shadow maps and ambient light as surfaces are lit by. Drawn as a flat
// picture, a tile for each slice (`volumetric_fog_grid.wgsl`), because only
// what's drawn, not what's computed, can read the view's lights and shadows as
// Bevy gives them.

#import bevy_core_pipeline::fullscreen_vertex_shader::FullscreenVertexOutput
#import bevy_pbr::{
    clustered_forward,
    shadows,
    mesh_view_bindings::{view, lights, clusterable_objects},
    mesh_view_types::{POINT_LIGHT_FLAGS_SHADOWS_ENABLED_BIT, POINT_LIGHT_FLAGS_SPOT_LIGHT_Y_NEGATIVE, POINT_LIGHT_FLAGS_AFFECTS_LIGHTMAPPED_MESH_DIFFUSE_BIT, DIRECTIONAL_LIGHT_FLAGS_SHADOWS_ENABLED_BIT},
}
#import nos::volumetric_fog::{FogGrid, slice_start, tile_corner}
#ifdef IRRADIANCE_VOLUMES_ARE_USABLE
#import bevy_pbr::mesh_view_bindings::{light_probes, irradiance_volume_sampler}
#import bevy_pbr::light_probe::transpose_affine_matrix
#ifdef MULTIPLE_LIGHT_PROBES_IN_ARRAY
#import bevy_pbr::mesh_view_bindings::irradiance_volumes as probe_textures
#else
#import bevy_pbr::mesh_view_bindings::irradiance_volume as probe_texture
#endif
#endif

// `shader_numbers` in `volumetric_fog.rs`.
struct Fog {
    columns: u32,
    lines: u32,
    slices: u32,
    across: u32,
    reach: f32,
    // The share of light lost in a metre (extinction).
    density: f32,
    // The share of the light it meets that it passes on (albedo).
    brightness: f32,
    // -0.9 to 0.9: how much of it goes on the way it was going.
    scattering: f32,
    // Left, top, width, height, pixels.
    viewport: vec4<f32>,
    // Places looked at in each cell, at most MOST_SAMPLES.
    samples: u32,
    // Times the sun's light.
    sun_glow: f32,
    // Times the light probes' light (an Effect Volume's Fog baked light).
    baked_glow: f32,
    unused: u32,
}

// One of Bevy's lights, at its place in their list (`fog_lamp`).
struct FogLamp {
    // Times its light.
    glow: f32,
    // The light whose shadow map shadows it, or NO_SHADOW.
    caster: u32,
}

@group(1) @binding(0) var<uniform> fog: Fog;
@group(1) @binding(1) var<storage, read> fog_lamps: array<FogLamp>;

const NO_SHADOW: u32 = 0xffffffffu;
const MOST_SAMPLES: u32 = 4u;
// As AMBIENT_SHARE in `lighting.rs`.
const AMBIENT_SHARE: f32 = 0.452;
// Nothing shadows ambient light, so all of it would show in every dark corner of
// a house and drown the shafts. A quarter makes fog as bright beside a surface
// in ambient light as beside one in a lamp's.
const AMBIENT_IN_FOG: f32 = 0.25;
// As in `nos_vertex_lit.wgsl`.
const MOST_LIGHT: f32 = 64.0;
const PI: f32 = 3.14159265;
// The cameras' usual exposure, which the light probes' light has been through
// (`lightmap::baked_exposure`, as in `nos_vertex_lit.wgsl`).
const BAKED_EXPOSURE: f32 = 0.001001907888464288;

// The light of the level's light probes at `at` (`lightmap::show_light_probes`):
// the Baked lights' own light, which have no real-time light (Unreal: a Static
// light's light in volumetric fog comes from the volumetric lightmap), and what
// bounces off the level. Light from all around turns towards the eye evenly
// (1 / 4π of it), and a light shining from one way gives the six ways about 4/π
// times its light between them (from 1 to √3), so the fog takes their average.
// Before the view's exposure, times the fog's `baked_glow`. As `light_probes_light`
// there, the view's own list of volumes, not Bevy's clusters, and just past every
// volume's edge the nearest's edge probes, fading out over one probe spacing, so
// fog leaving the grid isn't cut off from their light along a line.
fn light_probes_in_fog(at: vec3<f32>) -> vec3<f32> {
#ifdef IRRADIANCE_VOLUMES_ARE_USABLE
    var nearest = -1;
    var nearest_at = vec3<f32>(0.0);
    var nearest_off = 3.4e38;
    for (var i = 0; i < light_probes.irradiance_volume_count; i = i + 1) {
        let volume = light_probes.irradiance_volumes[i];
        let inside = (transpose_affine_matrix(volume.light_from_world_transposed) * vec4<f32>(at, 1.0)).xyz;
        let off = max(max(abs(inside.x), abs(inside.y)), abs(inside.z));
        if off < nearest_off {
            nearest = i;
            nearest_at = inside;
            nearest_off = off;
        }
    }
    if nearest < 0 {
        return vec3<f32>(0.0);
    }
    let volume = light_probes.irradiance_volumes[nearest];
#ifdef MULTIPLE_LIGHT_PROBES_IN_ARRAY
    let texture = probe_textures[volume.cubemap_index];
#else
    let texture = probe_texture;
#endif
    let atlas = vec3<f32>(textureDimensions(texture));
    let probes = vec3<f32>(textureDimensions(texture) / vec3<u32>(1u, 2u, 3u));
    // How many probe spacings past the edge, along the furthest way out.
    let past = max(abs(nearest_at) - vec3<f32>(0.5), vec3<f32>(0.0)) * probes;
    let fade = clamp(1.0 - max(max(past.x, past.y), past.z), 0.0, 1.0);
    if fade <= 0.0 {
        return vec3<f32>(0.0);
    }
    let inside = clamp(nearest_at, vec3<f32>(-0.5), vec3<f32>(0.5));
    let uvw = clamp((inside + 0.5) * probes, vec3<f32>(0.5), probes - vec3<f32>(0.5)) / atlas;
    var sum = vec3<f32>(0.0);
    for (var axis = 0; axis < 3; axis = axis + 1) {
        for (var half = 0; half < 2; half = half + 1) {
            let offset = vec3<f32>(0.0, f32(half) * 0.5, f32(axis) / 3.0);
            sum = sum + textureSampleLevel(texture, irradiance_volume_sampler, uvw + offset, 0.0).rgb;
        }
    }
    return sum / 6.0 * volume.intensity * fade * fog.baked_glow / BAKED_EXPOSURE;
#else
    return vec3<f32>(0.0);
#endif
}

// How much of the light going one way turns towards the eye (`towards`: the
// cosine of the turn, 1 straight on), for each unit of it (Henyey-Greenstein).
fn turned_to_eye(towards: f32) -> f32 {
    let g = fog.scattering;
    let below = max(1.0 + g * g - 2.0 * g * towards, 1e-4);
    return (1.0 - g * g) / (4.0 * PI * below * sqrt(below));
}

// The way from the eye through `uv` of the view, in the view's own space.
fn way_through(uv: vec2<f32>) -> vec3<f32> {
    let place = view.view_from_clip * vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 1.0, 1.0);
    return normalize(place.xyz / place.w);
}

fn in_world(way: vec3<f32>) -> vec3<f32> {
    return (view.world_from_view * vec4<f32>(way, 0.0)).xyz;
}

// How much of a spot light's light goes this way: none outside its cone.
fn in_cone(light_id: u32, way: vec3<f32>) -> f32 {
    let light = &clusterable_objects.data[light_id];
    let packed = (*light).light_custom_data;
    var middle = vec3<f32>(packed.x, sqrt(max(0.0, 1.0 - packed.x * packed.x - packed.y * packed.y)), packed.y);
    if ((*light).flags & POINT_LIGHT_FLAGS_SPOT_LIGHT_Y_NEGATIVE) != 0u {
        middle.y = -middle.y;
    }
    let inside = clamp(dot(middle, way) * packed.z + packed.w, 0.0, 1.0);
    return inside * inside;
}

@fragment
fn light_fog(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let grid = FogGrid(fog.columns, fog.lines, fog.slices, fog.across, fog.reach);
    let texel = vec2<u32>(in.position.xy);
    if texel.y == 0u {
        return vec4<f32>(0.0);
    }
    let tile = vec2<u32>(texel.x / grid.columns, (texel.y - 1u) / grid.lines);
    let slice = tile.y * grid.across + tile.x;
    if tile.x >= grid.across || slice >= grid.slices {
        return vec4<f32>(0.0);
    }
    let cell = texel - tile_corner(grid, slice);
    let size = vec2<f32>(f32(grid.columns), f32(grid.lines));
    let start = slice_start(grid, f32(slice));
    let end = slice_start(grid, f32(slice) + 1.0);

    // A few places in the cell. Cells next to each other look at other ones, in
    // blocks of 2 by 2, which the next step averages: smooth edges of light
    // without a grain.
    var block = array<u32, 4>(0u, 2u, 3u, 1u);
    let turn = block[(cell.y & 1u) * 2u + ((cell.x + slice) & 1u)];
    var ways: array<vec3<f32>, 4>;
    var places: array<vec3<f32>, 4>;
    var depths: array<f32, 4>;
    for (var s = 0u; s < fog.samples; s = s + 1u) {
        let n = f32(s * 4u + turn);
        let aside = fract(vec2<f32>(0.5) + n * vec2<f32>(0.7548777, 0.5698403)) - 0.5;
        let way = way_through((vec2<f32>(cell) + 0.5 + aside) / size);
        let distance = mix(start, end, (f32(s) + (f32(turn) + 0.5) / 4.0) / f32(fog.samples));
        ways[s] = in_world(way);
        places[s] = view.world_position + ways[s] * distance;
        depths[s] = way.z * distance;
    }

    // From the sun or moon.
    var arriving = vec3<f32>(0.0);
    for (var i = 0u; i < lights.n_directional_lights; i = i + 1u) {
        let sun = &lights.directional_lights[i];
        let shadowed = ((*sun).flags & DIRECTIONAL_LIGHT_FLAGS_SHADOWS_ENABLED_BIT) != 0u;
        let shadows_end = (*sun).cascades[max((*sun).num_cascades, 1u) - 1u].far_bound;
        for (var s = 0u; s < fog.samples; s = s + 1u) {
            var lit = 1.0;
            if shadowed {
                let shadow = shadows::fetch_directional_shadow(i, vec4<f32>(places[s], 1.0), vec3<f32>(0.0), depths[s]);
                // They fade out where they end, as on surfaces.
                lit = mix(shadow, 1.0, smoothstep(0.9 * shadows_end, shadows_end, -depths[s]));
            }
            arriving = arriving + (*sun).color.rgb * (fog.sun_glow * lit * turned_to_eye(dot((*sun).direction_to_light.xyz, ways[s])));
        }
    }

    // From the lights that reach this part of the view, whatever their Light groups:
    // fog is no object, so it's in none.
    let uv = (vec2<f32>(cell) + 0.5) / size;
    let depth = way_through(uv).z * (start + end) * 0.5;
    let cluster = clustered_forward::fragment_cluster_index(uv * fog.viewport.zw + view.viewport.xy, depth, false);
    let ranges = clustered_forward::unpack_clusterable_object_index_ranges(cluster);
    // A light in the cell itself is spread over it, or it'd be one glaring
    // block.
    let across = length(way_through(uv + vec2<f32>(1.0, 0.0) / size) - way_through(uv)) * end;
    let spread = 0.25 * max(end - start, across) * max(end - start, across);
    // A tube light's parts come one after another and have the same shadows.
    var last_caster = NO_SHADOW;
    var known = array<f32, 4>(-1.0, -1.0, -1.0, -1.0);
    for (var i = ranges.first_point_light_index_offset; i < ranges.first_reflection_probe_index_offset; i = i + 1u) {
        let light_id = clustered_forward::get_clusterable_object_id(i);
        let lamp = fog_lamps[light_id];
        let light = &clusterable_objects.data[light_id];
        let color = (*light).color_inverse_square_range.rgb * lamp.glow;
        if all(color <= vec3<f32>(0.0)) {
            continue;
        }
        // As surfaces are lit by it (`even_fade` in `nos_vertex_lit.wgsl`).
        let evenly = ((*light).flags & POINT_LIGHT_FLAGS_AFFECTS_LIGHTMAPPED_MESH_DIFFUSE_BIT) == 0u;
        // Its Fade curve less 2 (`light_looks` there), 0 if it isn't set.
        let curve = unpack2x16snorm((*light).texture_index).x * 14.0;
        let is_spot = i >= ranges.first_spot_light_index_offset;
        var caster = lamp.caster;
        if caster != NO_SHADOW && (clusterable_objects.data[caster].flags & POINT_LIGHT_FLAGS_SHADOWS_ENABLED_BIT) == 0u {
            caster = NO_SHADOW;
        }
        if caster != last_caster {
            last_caster = caster;
            known = array<f32, 4>(-1.0, -1.0, -1.0, -1.0);
        }
        var sum = 0.0;
        for (var s = 0u; s < fog.samples; s = s + 1u) {
            let offset = places[s] - (*light).position_radius.xyz;
            let square = dot(offset, offset);
            let share = square * (*light).color_inverse_square_range.w;
            if share >= 1.0 {
                continue;
            }
            let way = offset / max(sqrt(square), 1e-4);
            // As Bevy's lights fade, and gone at their range.
            let fade = 1.0 - share * share;
            var light_here = fade * fade / max(square + spread, 1e-4);
            if evenly {
                let left = 1.0 - sqrt(share);
                light_here = 81.0 / 4.0 * left * left * (*light).color_inverse_square_range.w;
                if curve != 0.0 {
                    light_here = light_here * pow(max(left, 0.0001), curve);
                }
            }
            if is_spot {
                light_here = light_here * in_cone(light_id, way);
            }
            if light_here <= 0.0 {
                continue;
            }
            if caster != NO_SHADOW {
                if known[s] < 0.0 {
                    let place = vec4<f32>(places[s], 1.0);
                    if is_spot {
                        known[s] = shadows::fetch_spot_shadow(caster, place, vec3<f32>(0.0), clusterable_objects.data[caster].shadow_map_near_z);
                    } else {
                        known[s] = shadows::fetch_point_shadow(caster, place, vec3<f32>(0.0));
                    }
                }
                light_here = light_here * known[s];
            }
            sum = sum + light_here * turned_to_eye(dot(-way, ways[s]));
        }
        arriving = arriving + color * sum;
    }

    // The Baked lights' light from the light probes, at the cell's middle: they're
    // further apart than its places.
    var middle = vec3<f32>(0.0);
    for (var s = 0u; s < fog.samples; s = s + 1u) {
        middle = middle + places[s];
    }
    arriving = arriving + light_probes_in_fog(middle / f32(fog.samples)) * f32(fog.samples);

    // Ambient light comes from all around and goes on all around.
    let from_around = lights.ambient_color.rgb * (AMBIENT_SHARE * AMBIENT_IN_FOG);
    let sent = (arriving / f32(fog.samples) + from_around) * fog.brightness * view.exposure;
    return vec4<f32>(clamp(sent, vec3<f32>(0.0), vec3<f32>(MOST_LIGHT)), 1.0);
}
