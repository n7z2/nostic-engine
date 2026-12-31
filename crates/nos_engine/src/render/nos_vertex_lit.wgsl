// PS2-style vertex lit material.
//
// * All lighting is evaluated PER VERTEX and Gouraud-interpolated, like the
//   PS2's fixed function style pipelines (VU1 lighting).
// * Vertex colours (COLOR_0) hold BAKED lighting (from Blender or the
//   in-engine baker). Dynamic point lights are added on top.
// * Fog is per vertex, as on the GS.
// * Output is quantised to `color_levels` per channel (31 = 16-bit RGB555
//   framebuffer) with a 4x4 ordered (Bayer) dither.
// * With PER_PIXEL (the Lighting Method set to per-pixel), surfaces are lit at
//   each pixel by Bevy's real-time lights instead, with Bevy's physically
//   based lighting and a share of each point light bounced back from the room;
//   baked light, ambient + sun and the per-vertex lights aren't worked out
//   (only Baked Lighting and Vertex Colors still show the per-vertex data).
//   Fog is worked out per pixel too; textures, colour levels and dither stay. A
//   model's normal map (NOS_NORMAL_MAP) and roughness / metal map are read
//   only then. Lights that cast shadows darken what's in their shadow, their
//   bounced light too, so neither goes through walls; a tube light's row of
//   lights is shadowed from its middle (our own light loop, as Bevy's
//   `apply_pbr_lighting` with the same functions, for that). A light with a Bulb
//   size has soft-edged shadows (`soft_shadows.wgsl`).
// * A light lights only what shares a Light group with it (`light_groups.rs`),
//   whichever the lighting method.
// * With SCREEN_SPACE_AMBIENT_OCCLUSION (Bevy's switch, set with ours:
//   `ambient_occlusion.rs`) the light from all around, ambient and bounced, is
//   darkened where things close by are in its way.
// * In a view with volumetric fog (`volumetric_fog.rs`, per pixel) each surface,
//   see-through ones too, gets the light of the fog in front of it and is hidden
//   by it, or by the distance fog where that hides more.
// * With HIGH_RANGE (per pixel, the view has bloom or tone mapping) light stays
//   as bright as it is, and colour levels and dither come after tone mapping
//   (`picture.wgsl`).
// * With NOS_LAYERS (`texture_layers.rs`) up to three textures are blended over
//   the surface's own where they're painted: in the mesh's painted colours, worked
//   out per vertex, or with NOS_LAYER_MASK in an image.
// * With VISIBILITY_RANGE_DITHER (Bevy's, for what's hidden with distance:
//   `copies.rs`) it fades out pixel by pixel, in the pattern colours dither in.
// * With NOS_SWAY the wind moves its corners (`wind.wgsl`), by their height or
//   with NOS_SWAY_PAINTED by what's painted (NOS_PAINTED: the mesh's painted
//   colours are given, for this or for layers).
// * Leaves (`leaves.rs`): with NOS_TURN_BACKS the backs of faces are drawn and lit
//   from their side; with NOS_OTHER_NORMALS the normals aren't the surface's own
//   (a grass blade's are its ground's), so both sides are lit alike; with NOS_CROWN
//   they point out of its object's crown, worked out here.
// * With NOS_OWN_LIGHT (`OwnLight`) only the material's own light reaches it, which
//   is then in `sun_dir`, `sun_color` and `ambient`, per pixel too.
// * Per pixel, an object with a lightmap (`lightmap/mod.rs`: its page among its mesh's
//   flags, its place on it as its second UVs, VERTEX_UVS_B) has the Baked lights'
//   light from it: their real-time light is left out, and Both lights' diffuse
//   light (their shiny spots stay). Baked Lighting shows the lightmap.
// * Per pixel, with IRRADIANCE_VOLUME (the level's light probes, shown as one of
//   Bevy's irradiance volumes: `lightmap::show_light_probes`), what has no
//   lightmap gets the light bounced off the level from the probes, in place of
//   the share Baked and Both lights give back from the room. Baked Lighting
//   shows it too.
// * With NOS_GRAPH the material is built from blocks (`material/graph.rs`): their
//   function, written between GRAPH CODE START and END in this shader's copy for
//   them (`graph_shader_source`), gives its colour (lit as any), its glow (added
//   once lit) and its alpha, in place of its texture times its colour.

#import bevy_pbr::{
    mesh_functions,
    mesh_bindings,
    forward_io::Vertex,
    view_transformations::position_world_to_clip,
    mesh_view_bindings::{view, globals},
}

#ifdef SKINNED
#import bevy_pbr::skinning
#endif

#ifdef NOS_SWAY
#import nos::wind::swayed
#endif

#ifdef PER_PIXEL
// `ambient` as `pbr_ambient`: plain `ambient` is a field of ours, which
// naga_oil would take for this import, whichever lighting method (and wait for
// a module that never comes: nothing drawn, no error).
#import bevy_pbr::{
    pbr_functions,
    lighting,
    ambient as pbr_ambient,
    clustered_forward,
    mesh_types::MESH_FLAGS_SHADOW_RECEIVER_BIT,
    mesh_view_types::{POINT_LIGHT_FLAGS_SHADOWS_ENABLED_BIT, POINT_LIGHT_FLAGS_SPOT_LIGHT_Y_NEGATIVE, POINT_LIGHT_FLAGS_AFFECTS_LIGHTMAPPED_MESH_DIFFUSE_BIT, DIRECTIONAL_LIGHT_FLAGS_SHADOWS_ENABLED_BIT, DIRECTIONAL_LIGHT_FLAGS_AFFECTS_LIGHTMAPPED_MESH_DIFFUSE_BIT},
    mesh_view_bindings::{clusterable_objects, lights},
    shadows,
}
#import bevy_pbr::mesh_view_bindings::{view_transmission_texture, view_transmission_sampler}
#import nos::volumetric_fog::fog_at
#import nos::soft_shadows::{soft_point_shadow, soft_spot_shadow}
#ifdef IRRADIANCE_VOLUME
#import bevy_pbr::mesh_view_bindings::{light_probes, irradiance_volume_sampler}
#import bevy_pbr::light_probe::transpose_affine_matrix
#ifdef MULTIPLE_LIGHT_PROBES_IN_ARRAY
#import bevy_pbr::mesh_view_bindings::irradiance_volumes as probe_textures
#else
#import bevy_pbr::mesh_view_bindings::irradiance_volume as probe_texture
#endif
#endif
#ifdef SCREEN_SPACE_AMBIENT_OCCLUSION
#import bevy_pbr::mesh_view_bindings::screen_space_ambient_occlusion_texture
#endif
#endif

const FLAG_UNLIT: u32 = 1u;
const FLAG_VCOL_IS_LIGHTING: u32 = 2u;
const FLAG_ALPHA_MASK: u32 = 4u;
// Added to what's behind it: fire, sparks.
const FLAG_ADD: u32 = 8u;
// Neither opaque nor a cut-out: glass, glows, particles.
const FLAG_SEE_THROUGH: u32 = 16u;

// How surfaces are drawn (`DrawMode`), in bits 8 to 11 of the flags.
const DRAW_LIT: u32 = 0u;
const DRAW_UNLIT: u32 = 1u;
const DRAW_WIREFRAME: u32 = 2u;
const DRAW_LIT_WIREFRAME: u32 = 3u;
const DRAW_LIGHTING_ONLY: u32 = 4u;
const DRAW_LIGHT_COMPLEXITY: u32 = 5u;
const DRAW_COLLISION: u32 = 6u;
const DRAW_VERTEX_COLORS: u32 = 7u;
const DRAW_BAKED_LIGHTING: u32 = 8u;
const DRAW_LIGHTMAP_TEXELS: u32 = 9u;
// `MeshTag`s in DRAW_COLLISION.
const COLLISION_STAYS: u32 = 1u;
const COLLISION_MOVES: u32 = 2u;

fn draw_mode() -> u32 {
    return (material.flags >> 8u) & 15u;
}

// Black for none, then blue, green, yellow, red; white for 5 or more.
fn complexity_color(count: u32) -> vec3<f32> {
    var ramp = array<vec3<f32>, 6>(
        vec3<f32>(0.0, 0.0, 0.0),
        vec3<f32>(0.0, 0.15, 0.8),
        vec3<f32>(0.0, 0.7, 0.1),
        vec3<f32>(0.9, 0.85, 0.0),
        vec3<f32>(0.9, 0.1, 0.0),
        vec3<f32>(1.0, 1.0, 1.0),
    );
    return ramp[min(count, 5u)];
}

struct NosMaterial {
    base_color: vec4<f32>,
    // Lit per pixel: x roughness, y metalness, z the share of each point light
    // bounced back from the room.
    surface: vec4<f32>,
    // A light of its own (NOS_OWN_LIGHT), else 0: from all around, a unit vector
    // TOWARDS it, its colour. The level's light is `NosLevelLight`.
    own_ambient: vec4<f32>,
    own_sun_dir: vec4<f32>,
    own_sun_color: vec4<f32>,
    // xy: how often the texture repeats, zw: how far it moves per second
    tiling: vec4<f32>,
    flags: u32,
    color_levels: f32,
    dither: f32,
    // Texture layers: xy how often each repeats, z 1 if it has a texture
    layer_tiling: array<vec4<f32>, 3>,
    // How the wind moves it (`swayed` in `wind.wgsl`), and where it's held
    sway: vec4<f32>,
    sway_held: vec4<f32>,
    // From the world to its object's crown (`leaves.rs`, NOS_CROWN): columns, then
    // the translation
    crown: array<vec4<f32>, 4>,
};

// From 100, clear of Bevy's standard material's, which per-pixel lighting's
// imports bring.
@group(2) @binding(100) var<uniform> material: NosMaterial;

// The level's light as every surface sees it this frame, the same for all
// materials (`level_light.rs`): one buffer written each frame, so a moving sun or
// a flickering light changes no material.
struct NosLevelLight {
    ambient: vec4<f32>,
    // xyz: unit vector pointing TOWARDS the sun, w: the spot light's Light groups
    sun_dir: vec4<f32>,
    sun_color: vec4<f32>,
    // rgb: the fog's colour, a: the height it thins out from
    fog_color: vec4<f32>,
    // x: start, y: end, z: how much it hides at most, 0 for no fog, w: how fast
    // it thins out higher up, a metre (0 as thick at every height)
    fog_params: vec4<f32>,
    // The dynamic lights lit per vertex. xyz: world position, w: range
    point_pos: array<vec4<f32>, 8>,
    // rgb: colour * intensity, w: its Light groups
    point_color: array<vec4<f32>, 8>,
    // xyz: from the middle of a tube light to its end, w: its Fade curve
    point_axis: array<vec4<f32>, 8>,
    // xyz: direction a spot light shines, w: cosine of its edge, below -1 for none
    point_dir: array<vec4<f32>, 8>,
    // The flashlight. xyz: world position, w: range
    spot_pos: vec4<f32>,
    // xyz: direction it shines, w: cosine of the cone's edge
    spot_dir: vec4<f32>,
    // rgb: colour * intensity, w: its Fade curve, 0 for no spot light
    spot_color: vec4<f32>,
    light_count: u32,
};
@group(2) @binding(115) var<storage, read> level_light: NosLevelLight;

#ifdef NOS_GPU_PARTICLES
// Particles worked out on the graphics card (`particles/gpu.rs`, `gpu_particles.wgsl`):
// each quad of the mesh is one, its place in this list as its corners' depth. Must
// match `NosGpuParticle` in `gpu_particles.wgsl`.
struct NosGpuParticle {
    // Where, and its age in seconds.
    at_age: vec4<f32>,
    // Metres a second, and how long it lives.
    speed_life: vec4<f32>,
    // Linear, as it's drawn.
    colour: vec4<f32>,
    // Half its streak along its way, and half its size.
    stretch_half: vec4<f32>,
    // Its own place in the wandering, and 1 if it's streaked.
    seed: vec4<f32>,
};
@group(2) @binding(116) var<storage, read> gpu_particles: array<NosGpuParticle>;
#endif

// The light from all around, towards the sun and the sun's colour: with
// NOS_OWN_LIGHT the material's own light's, else the level's.
fn ambient_light() -> vec3<f32> {
#ifdef NOS_OWN_LIGHT
    return material.own_ambient.rgb;
#else
    return level_light.ambient.rgb;
#endif
}
fn towards_sun() -> vec3<f32> {
#ifdef NOS_OWN_LIGHT
    return material.own_sun_dir.xyz;
#else
    return level_light.sun_dir.xyz;
#endif
}
fn sun_light() -> vec3<f32> {
#ifdef NOS_OWN_LIGHT
    return material.own_sun_color.rgb;
#else
    return level_light.sun_color.rgb;
#endif
}
// How many of the level's dynamic lights there are: none with a light of its own.
fn dynamic_light_count() -> u32 {
#ifdef NOS_OWN_LIGHT
    return 0u;
#else
    return level_light.light_count;
#endif
}
// The fog's colour and settings (`NosLevelLight`): none with a light of its own.
fn fog_colour() -> vec4<f32> {
#ifdef NOS_OWN_LIGHT
    return vec4<f32>(0.0);
#else
    return level_light.fog_color;
#endif
}
fn fog_settings() -> vec4<f32> {
#ifdef NOS_OWN_LIGHT
    return vec4<f32>(0.0);
#else
    return level_light.fog_params;
#endif
}
@group(2) @binding(101) var base_texture: texture_2d<f32>;
@group(2) @binding(102) var base_sampler: sampler;
// glTF's: which way the surface faces, in the mesh's tangent space. Built from
// blocks (NOS_GRAPH): their second texture, in either lighting method.
@group(2) @binding(103) var normal_texture: texture_2d<f32>;
@group(2) @binding(104) var normal_sampler: sampler;
// glTF's: roughness in green, metalness in blue, times the material's own
// (white when there's none, so the material's own). Built from blocks: their
// third texture.
@group(2) @binding(105) var metallic_roughness_texture: texture_2d<f32>;
@group(2) @binding(106) var metallic_roughness_sampler: sampler;
#ifdef PER_PIXEL
// The level's lightmaps, a page in each layer (`lightmap/mod.rs`).
@group(2) @binding(112) var lightmap_pages: texture_2d_array<f32>;
@group(2) @binding(113) var lightmap_sampler: sampler;
#endif
#ifdef NOS_LAYERS
// One layer for each of red, green and blue.
@group(2) @binding(107) var layer_textures: texture_2d_array<f32>;
@group(2) @binding(108) var layer_sampler: sampler;
#ifdef NOS_LAYER_MASK
@group(2) @binding(109) var layer_mask: texture_2d<f32>;
@group(2) @binding(110) var layer_mask_sampler: sampler;
#endif
#endif
#ifdef NOS_GRAPH
// GRAPH INPUTS START
// GRAPH HELPERS START (also in screen-effect and widget materials' shaders)
// What a material's blocks make (`nos_graph_surface`).
struct NosGraphSurface {
    colour: vec3<f32>,
    glow: vec3<f32>,
    see_through: f32,
    cut_out: f32,
};
// What its blocks give it as it's drawn: numbers, colours (linear), tiling,
// speeds, noise sizes (`NosGraphValues` in `render/mod.rs`).
struct NosGraphValues {
    values: array<vec4<f32>, 16>,
};
// Its textures are `base_texture`, `normal_texture` and
// `metallic_roughness_texture`, each read with `base_sampler`.
// A random number from 0 to 1 for each corner of the grid: from whole numbers (a
// hash of sines differs by a hair between neighbours as the compiler rewrites it,
// which shows as steps).
fn nos_noise_corner(corner: vec2<f32>) -> f32 {
    let at = vec2<u32>(vec2<i32>(corner));
    var h = (at.x * 1597334677u) ^ (at.y * 3812015801u);
    h = h * 747796405u + 2891336453u;
    h = ((h >> ((h >> 28u) + 4u)) ^ h) * 277803737u;
    h = (h >> 22u) ^ h;
    return f32(h) / 4294967295.0;
}
// Soft random clouds from 0 to 1: random corners, smoothly between them.
fn nos_noise(at: vec2<f32>) -> f32 {
    let corner = floor(at);
    let inside = fract(at);
    let smooth_by = inside * inside * (3.0 - 2.0 * inside);
    let low = mix(nos_noise_corner(corner), nos_noise_corner(corner + vec2<f32>(1.0, 0.0)), smooth_by.x);
    let high = mix(nos_noise_corner(corner + vec2<f32>(0.0, 1.0)), nos_noise_corner(corner + vec2<f32>(1.0, 1.0)), smooth_by.x);
    return mix(low, high, smooth_by.y);
}
// GRAPH HELPERS END
@group(2) @binding(114) var<uniform> graph: NosGraphValues;
// GRAPH INPUTS END
// GRAPH CODE START
// (Each material's own, from its blocks: this one only for the vertex stage.)
fn nos_graph_surface(in: NosVertexOutput) -> NosGraphSurface {
    var out: NosGraphSurface;
    out.colour = vec3<f32>(1.0);
    out.glow = vec3<f32>(0.0);
    out.see_through = 1.0;
    out.cut_out = 1.0;
    return out;
}
// GRAPH CODE END
#endif

struct NosVertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) light: vec4<f32>,
    @location(2) fog: f32,
    @location(3) world_position: vec3<f32>,
    @location(4) normal: vec3<f32>,
#ifdef PER_PIXEL
    // The vertex colour when it tints the surface (not when it's baked light).
    @location(5) tint: vec3<f32>,
#ifdef NOS_NORMAL_MAP
#ifdef VERTEX_TANGENTS
    @location(6) tangent: vec4<f32>,
#endif
#endif
#endif
    // Bevy's flags for the mesh: whether shadows fall on it; with our own, its Light
    // groups.
    @location(7) @interpolate(flat) mesh_flags: u32,
#ifdef NOS_LAYERS
    // The mesh's own, before any tiling.
    @location(8) mesh_uv: vec2<f32>,
#ifndef NOS_LAYER_MASK
    @location(9) painted: vec3<f32>,
#endif
#endif
#ifdef VISIBILITY_RANGE_DITHER
    // 1 to 16: how far gone it is with distance.
    @location(10) @interpolate(flat) gone: i32,
#endif
#ifdef NOS_TURN_BACKS
#ifndef PER_PIXEL
    // `light` as it'd be facing the other way.
    @location(11) back_light: vec3<f32>,
#endif
#endif
#ifdef PER_PIXEL
#ifdef VERTEX_UVS_B
    // Where on its lightmap's page.
    @location(12) uv_b: vec2<f32>,
#endif
#endif
#ifdef NOS_GRAPH
    // The mesh's painted colour, for its blocks.
    @location(13) graph_colour: vec4<f32>,
#endif
};

// Where the Light groups of a mesh's object are among Bevy's flags for it
// (`light_groups.rs`): group 1 as 1, 2 as 2, 3 as 4, less what every object has,
// group 1, so 0 for those.
const MESH_GROUPS_SHIFT: u32 = 16u;
const EVERY_GROUPS: u32 = 1u;

fn groups_of(mesh_flags: u32) -> u32 {
    return ((mesh_flags >> MESH_GROUPS_SHIFT) & 7u) ^ EVERY_GROUPS;
}

// Baked light for objects that move, packed by `ObjectLight::pack`.
fn object_light(bits: u32, n: vec3<f32>) -> vec3<f32> {
    let root = vec3<f32>(vec3<u32>(bits, bits >> 5u, bits >> 10u) & vec3<u32>(31u)) / 31.0;
    let color = root * root * 2.0;
    let flat = (vec2<f32>(vec2<u32>(bits >> 15u, bits >> 21u) & vec2<u32>(63u)) - 1.0) / 31.0 - 1.0;
    var dir = vec3<f32>(flat, 1.0 - abs(flat.x) - abs(flat.y));
    if dir.z < 0.0 {
        let s = select(vec2<f32>(1.0), vec2<f32>(-1.0), flat < vec2<f32>(0.0));
        dir = vec3<f32>((1.0 - abs(flat.yx)) * s, dir.z);
    }
    let share = f32(bits >> 27u) / 31.0;
    // Wraps around the object, as light in a room does.
    let facing = dot(n, normalize(dir)) * 0.5 + 0.5;
    return color * mix(1.0, facing * facing, share);
}

// Static / "sky" light: ambient + sun (or what a moving object picks up where
// it stands), unless the vertex colour is baked light, which replaces it.
fn sky_or_baked_light(vcol: vec4<f32>, n: vec3<f32>, instance_index: u32) -> vec3<f32> {
    var light = ambient_light() + sun_light() * max(dot(n, towards_sun()), 0.0);
#ifndef NOS_OWN_LIGHT
    let object_bits = mesh_functions::get_tag(instance_index);
    if object_bits != 0u {
        light = object_light(object_bits, n);
    }
#endif
#ifdef VERTEX_COLORS
    if (material.flags & FLAG_VCOL_IS_LIGHTING) != 0u {
        // Baked lighting replaces ambient + sun.
        light = vcol.rgb;
    } else {
        light = light * vcol.rgb;
    }
#endif
    return light;
}

// How much of a light is left with `left` of the way to its Reach to go (1 at the
// light, 0 at its Reach), along its Fade `curve`. As `faded` in
// `light_settings.rs`; the usual curve, 2, without `pow`.
fn faded(left: f32, curve: f32) -> f32 {
    if curve == 2.0 {
        return left * left;
    }
    return pow(left, curve);
}

#ifndef PER_PIXEL
// All the light at a corner facing `n`: what's baked or from all around, and the
// dynamic lights, of which it counts how many reach it.
fn light_at_corner(vcol: vec4<f32>, n: vec3<f32>, at: vec3<f32>, instance_index: u32, reaching: ptr<function, u32>) -> vec3<f32> {
    let static_light = sky_or_baked_light(vcol, n, instance_index);
    // Dynamic point lights.
    var dynamic_light = vec3<f32>(0.0, 0.0, 0.0);
    let groups = groups_of(mesh_bindings::mesh[instance_index].flags);
    for (var i = 0u; i < dynamic_light_count(); i = i + 1u) {
        if (u32(level_light.point_color[i].w) & groups) == 0u {
            continue;
        }
        let axis = level_light.point_axis[i].xyz;
        let middle = level_light.point_pos[i].xyz;
        // The nearest point of a tube.
        let along = clamp(dot(at - middle, axis) / max(dot(axis, axis), 0.0001), -1.0, 1.0);
        let to_light = middle + axis * along - at;
        let dist = length(to_light);
        let range = max(level_light.point_pos[i].w, 0.001);
        let atten = clamp(1.0 - dist / range, 0.0, 1.0);
        let ndl = max(dot(n, to_light / max(dist, 0.0001)), 0.0);
        let edge = level_light.point_dir[i].w;
        var cone = 1.0;
        if edge >= -1.0 {
            let inside = (dot(-to_light / max(dist, 0.0001), level_light.point_dir[i].xyz) - edge) / max(1.0 - edge, 0.0001);
            cone = smoothstep(0.0, 0.7, inside);
        }
        dynamic_light = dynamic_light + level_light.point_color[i].rgb * ndl * faded(atten, level_light.point_axis[i].w) * cone;
        if atten * cone > 0.0 {
            *reaching = *reaching + 1u;
        }
    }
    if draw_mode() == DRAW_BAKED_LIGHTING {
        dynamic_light = vec3<f32>(0.0);
    }
    // PS2 vertex colours are 2x overbright (0x80 == 1.0), so allow up to 2.
    return min(static_light + dynamic_light, vec3<f32>(2.0, 2.0, 2.0));
}
#endif

// How thick the fog is on the way from a height `a` to `b`, as a share of its
// thickness at its own height: thinner above it, thicker below (the average of
// e^(-thinning * metres above it) along the way). 1 with no thinning.
fn fog_thickness(a: f32, b: f32) -> f32 {
    let thinning = fog_settings().w;
    if thinning <= 0.0 {
        return 1.0;
    }
    // At most e^8 times as thick far below it.
    let at_a = clamp(thinning * (a - fog_colour().a), -8.0, 80.0);
    let at_b = clamp(thinning * (b - fog_colour().a), -8.0, 80.0);
    if abs(at_a - at_b) < 1e-4 {
        return exp(-at_a);
    }
    return (exp(-at_b) - exp(-at_a)) / (at_a - at_b);
}

// How much the fog hides of what's at `at`, 0 to 1: from its start to its end
// away from the eye, as thick as it is on the way there, at most its strength.
fn distance_fog(at: vec3<f32>) -> f32 {
    let fog = fog_settings();
    let strength = fog.z;
    if strength <= 0.0 {
        return 0.0;
    }
    let d = distance(at, view.world_position);
    let span = max(fog.y - fog.x, 0.001);
    let by_distance = clamp((d - fog.x) / span, 0.0, 1.0);
    return clamp(by_distance * fog_thickness(view.world_position.y, at.y), 0.0, 1.0) * min(strength, 1.0);
}

@vertex
#ifdef NOS_PAINTED
fn vertex(vertex: Vertex, @location(8) painted: vec4<f32>) -> NosVertexOutput {
#else
fn vertex(vertex: Vertex) -> NosVertexOutput {
#endif
    var out: NosVertexOutput;

#ifdef SKINNED
    let world_from_local = skinning::skin_model(vertex.joint_indices, vertex.joint_weights, vertex.instance_index);
#else
    let world_from_local = mesh_functions::get_world_from_local(vertex.instance_index);
#endif

#ifdef NOS_GPU_PARTICLES
    // A particle's corner: facing the view, or streaked along its way, as the
    // processor's are (`Cloud::draw` in `particles.rs`). One that's not out is nowhere.
    let particle = gpu_particles[u32(vertex.position.z)];
    if particle.at_age.w >= particle.speed_life.w {
        out.clip_position = vec4<f32>(2.0, 2.0, 0.5, 1.0);
        return out;
    }
    let half = particle.stretch_half.w;
    let right = view.world_from_view[0].xyz;
    var across = right * half;
    var up = view.world_from_view[1].xyz * half;
    if particle.seed.y > 0.5 {
        up = particle.stretch_half.xyz;
        let side = cross(up, view.world_position - particle.at_age.xyz);
        across = select(right, normalize(side), dot(side, side) > 1e-12) * half;
    }
    let world_position = vec4<f32>(particle.at_age.xyz + across * vertex.position.x + up * vertex.position.y, 1.0);
#else
#ifdef NOS_SWAY
    // As in `nos_cutout_shadow.wgsl`.
    let at_rest = mesh_functions::mesh_position_local_to_world(world_from_local, vec4<f32>(vertex.position, 1.0));
#ifdef NOS_SWAY_PAINTED
    let share = painted.r;
#else
    let share = -1.0;
#endif
    let world_position = vec4<f32>(swayed(at_rest.xyz, material.sway, material.sway_held, mesh_functions::get_world_from_local(vertex.instance_index), share), 1.0);
#else
    let world_position = mesh_functions::mesh_position_local_to_world(world_from_local, vec4<f32>(vertex.position, 1.0));
#endif
#endif
    out.clip_position = position_world_to_clip(world_position.xyz);

#ifdef VERTEX_UVS_A
    out.uv = vertex.uv * material.tiling.xy + fract(material.tiling.zw * globals.time);
#else
    out.uv = vec2<f32>(0.0, 0.0);
#endif
#ifdef NOS_GPU_PARTICLES
    out.uv = vec2<f32>(vertex.position.x * 0.5 + 0.5, 0.5 - vertex.position.y * 0.5) * material.tiling.xy + fract(material.tiling.zw * globals.time);
#endif
#ifdef NOS_LAYERS
    out.mesh_uv = vec2<f32>(0.0, 0.0);
#ifdef VERTEX_UVS_A
    out.mesh_uv = vertex.uv;
#endif
#ifndef NOS_LAYER_MASK
    out.painted = painted.rgb;
#endif
#endif

    var normal = vec3<f32>(0.0, 1.0, 0.0);
#ifdef VERTEX_NORMALS
#ifdef SKINNED
    normal = skinning::skin_normals(world_from_local, vertex.normal);
#else
    normal = mesh_functions::mesh_normal_local_to_world(vertex.normal, vertex.instance_index);
#endif
#endif
#ifdef NOS_CROWN
    // Out of its object's crown, as `leaves::out_of_crown`, where it is at rest.
    let rest = mesh_functions::mesh_position_local_to_world(world_from_local, vec4<f32>(vertex.position, 1.0)).xyz;
    let to_crown = mat3x3<f32>(material.crown[0].xyz, material.crown[1].xyz, material.crown[2].xyz);
    normal = transpose(to_crown) * (to_crown * rest + material.crown[3].xyz);
    if dot(normal, normal) < 1e-12 {
        normal = vec3<f32>(0.0, 1.0, 0.0);
    }
#endif
    let n = normalize(normal);

    var vcol = vec4<f32>(1.0, 1.0, 1.0, 1.0);
#ifdef VERTEX_COLORS
    vcol = vertex.color;
#endif
#ifdef NOS_GPU_PARTICLES
    vcol = particle.colour;
#endif
#ifdef NOS_GRAPH
    out.graph_colour = vcol;
#endif

    let mode = draw_mode();
    var light = vcol.rgb;
    // How many dynamic lights reach it, for DRAW_LIGHT_COMPLEXITY.
    var reaching = 0u;
#ifdef NOS_TURN_BACKS
    var reaching_back = 0u;
#endif
    if mode == DRAW_UNLIT {
        light = vec3<f32>(1.0);
#ifdef VERTEX_COLORS
        if (material.flags & FLAG_VCOL_IS_LIGHTING) == 0u {
            light = vcol.rgb; // a tint, part of its colour
        }
#endif
    } else if mode == DRAW_VERTEX_COLORS {
        light = vcol.rgb;
#ifdef NOS_LAYERS
#ifndef NOS_LAYER_MASK
        // Not the light baked over them: that's Baked Lighting.
        light = painted.rgb;
#endif
#endif
    } else if mode == DRAW_COLLISION {
        let code = mesh_functions::get_tag(vertex.instance_index);
        var tint = vec3<f32>(0.25, 0.55, 1.0);
        if code == COLLISION_MOVES {
            tint = vec3<f32>(1.0, 0.55, 0.15);
        }
        // Shaded by which way it faces, so shapes read.
        let facing = 0.55 + 0.45 * max(dot(n, normalize(vec3<f32>(0.4, 1.0, 0.3))), 0.0);
        var shown = 0.0;
        if code == COLLISION_STAYS || code == COLLISION_MOVES {
            shown = 1.0;
        }
        light = tint * facing;
        vcol.a = shown;
    } else if (material.flags & FLAG_UNLIT) == 0u {
#ifdef PER_PIXEL
        // Lit in the fragment stage. Only Baked Lighting shows the per-vertex
        // data: the baked light, or ambient + sun where there is none.
        if mode == DRAW_BAKED_LIGHTING {
            light = min(sky_or_baked_light(vcol, n, vertex.instance_index), vec3<f32>(2.0));
        }
#else
        light = light_at_corner(vcol, n, world_position.xyz, vertex.instance_index, &reaching);
#ifdef NOS_TURN_BACKS
        out.back_light = light_at_corner(vcol, -n, world_position.xyz, vertex.instance_index, &reaching_back);
#endif
        if mode == DRAW_LIGHT_COMPLEXITY {
            light = complexity_color(reaching);
        }
#endif
    } else if mode == DRAW_LIGHT_COMPLEXITY {
        light = vec3<f32>(0.0); // lights don't reach it
    }
#ifdef NOS_TURN_BACKS
#ifndef PER_PIXEL
    if mode == DRAW_LIGHT_COMPLEXITY || mode == DRAW_UNLIT || mode == DRAW_VERTEX_COLORS || mode == DRAW_COLLISION || (material.flags & FLAG_UNLIT) != 0u {
        out.back_light = light;
    }
#endif
#endif
    out.light = vec4<f32>(light, vcol.a);
#ifdef VISIBILITY_RANGE_DITHER
    out.gone = mesh_functions::get_visibility_range_dither_level(vertex.instance_index, world_from_local[3]);
#endif
    out.world_position = world_position.xyz;
    out.normal = n;
    out.mesh_flags = mesh_bindings::mesh[vertex.instance_index].flags;
#ifdef PER_PIXEL
#ifdef VERTEX_UVS_B
    out.uv_b = vertex.uv_b;
#endif
    out.tint = vec3<f32>(1.0);
#ifdef VERTEX_COLORS
    if (material.flags & FLAG_VCOL_IS_LIGHTING) == 0u {
        out.tint = vcol.rgb;
    }
#endif
#ifdef NOS_NORMAL_MAP
#ifdef VERTEX_TANGENTS
    out.tangent = mesh_functions::mesh_tangent_local_to_world(world_from_local, vertex.tangent, vertex.instance_index);
#ifdef NOS_CROWN
    // Across the normal it now has.
    let along = out.tangent.xyz - n * dot(n, out.tangent.xyz);
    out.tangent = vec4<f32>(select(normalize(along), normalize(cross(n, vec3<f32>(0.0, 0.0, 1.0) + n.yzx)), dot(along, along) < 1e-12), out.tangent.w);
#endif
#endif
#endif
#endif

    // Per-vertex fog.
    out.fog = distance_fog(world_position.xyz);
    return out;
}

#ifdef HIGH_RANGE
// The most light kept: a lamp touching a wall gives no end of it, which bloom
// would spread over the whole view.
const MOST_LIGHT: f32 = 64.0;
#endif

// Also in `nos_cutout_shadow.wgsl`, which must leave out the same pixels.
fn bayer4(p: vec2<f32>) -> f32 {
    let x = u32(p.x) % 4u;
    let y = u32(p.y) % 4u;
    var m = array<f32, 16>(
        0.0, 8.0, 2.0, 10.0,
        12.0, 4.0, 14.0, 6.0,
        3.0, 11.0, 1.0, 9.0,
        15.0, 7.0, 13.0, 5.0,
    );
    return (m[y * 4u + x] + 0.5) / 16.0;
}

#ifdef NOS_TURN_BACKS
// Towards the view from the back of a face, when that's what is seen at this pixel;
// else nothing. Set as `fragment` starts.
var<private> seen_back: vec3<f32>;
#endif

// A normal, on the back of a face as it is there. Turned over with the face, so one
// that isn't across it (grass's, pointing up) stays as it was.
fn turned(normal: vec3<f32>) -> vec3<f32> {
#ifdef NOS_TURN_BACKS
    return normal - 2.0 * min(dot(normal, seen_back), 0.0) * seen_back;
#else
    return normal;
#endif
}

// The flashlight. Per pixel, where the PS2 would have projected a texture.
fn spot_light(in: NosVertexOutput) -> vec3<f32> {
#ifdef NOS_OWN_LIGHT
    // Only its own light reaches it.
    return vec3<f32>(0.0);
#else
    let mode = draw_mode();
    let lit = mode == DRAW_LIT || mode == DRAW_LIT_WIREFRAME || mode == DRAW_LIGHTING_ONLY;
    if !lit || (material.flags & FLAG_UNLIT) != 0u || level_light.spot_color.a == 0.0 {
        return vec3<f32>(0.0);
    }
    if (u32(level_light.sun_dir.w) & groups_of(in.mesh_flags)) == 0u {
        return vec3<f32>(0.0);
    }
    let to_light = level_light.spot_pos.xyz - in.world_position;
    let dist = max(length(to_light), 0.0001);
    let dir = to_light / dist;
    let edge = level_light.spot_dir.w;
    // 0 at the edge of the cone, 1 in the middle: a soft edge and a hot spot.
    let inside = clamp((dot(-dir, level_light.spot_dir.xyz) - edge) / (1.0 - edge), 0.0, 1.0);
    let cone = smoothstep(0.0, 0.7, inside) * (0.6 + 0.4 * inside);
    let fade = clamp(1.0 - dist / level_light.spot_pos.w, 0.0, 1.0);
    let facing = max(dot(turned(normalize(in.normal)), dir), 0.0);
    return level_light.spot_color.rgb * cone * faded(fade, level_light.spot_color.a) * facing;
#endif
}

#ifdef NOS_LAYERS
// How much of each layer is at this pixel, what's left being the surface's own
// texture. Same as `texture_layers::shares`.
fn layer_shares(in: NosVertexOutput) -> vec3<f32> {
#ifdef NOS_LAYER_MASK
    var painted = textureSample(layer_mask, layer_mask_sampler, in.mesh_uv).rgb;
#else
    var painted = in.painted;
#endif
    painted = painted * vec3<f32>(material.layer_tiling[0].z, material.layer_tiling[1].z, material.layer_tiling[2].z);
    return painted / max(painted.r + painted.g + painted.b, 1.0);
}

// The surface's own texture with the layers blended over it. One that isn't at
// this pixel isn't read.
fn with_layers(own: vec3<f32>, shares: vec3<f32>, mesh_uv: vec2<f32>) -> vec3<f32> {
    var color = own * (1.0 - shares.r - shares.g - shares.b);
    let dx = dpdx(mesh_uv);
    let dy = dpdy(mesh_uv);
    for (var i = 0; i < 3; i = i + 1) {
        let share = shares[i];
        if share > 0.0 {
            let repeats = material.layer_tiling[i].xy;
            color = color + textureSampleGrad(layer_textures, layer_sampler, mesh_uv * repeats, i, dx * repeats, dy * repeats).rgb * share;
        }
    }
    return color;
}
#endif

#ifdef PER_PIXEL
#ifdef NOS_OTHER_NORMALS
// The way the face at this pixel looks, or the other way. Set as `fragment` starts.
var<private> face_normal: vec3<f32>;
#endif

// No light's shadow map.
const NO_SHADOW: u32 = 0xffffffffu;

// A light that gives no light and casts shadows: a tube light's shadow light
// (`lighting::tube_shadow_light`), or one that lights nothing anyway.
fn is_tube_shadow(light_id: u32) -> bool {
    let light = &clusterable_objects.data[light_id];
    return ((*light).flags & POINT_LIGHT_FLAGS_SHADOWS_ENABLED_BIT) != 0u
        && all((*light).color_inverse_square_range.rgb == vec3<f32>(0.0));
}

// Whether `position` is further from a light than it reaches, where it gives
// nothing (as Bevy's getDistanceAttenuation): a part of the screen's lights
// often don't reach its every pixel.
fn out_of_reach(light_id: u32, position: vec3<f32>) -> bool {
    let light = &clusterable_objects.data[light_id];
    let offset = position - (*light).position_radius.xyz;
    return dot(offset, offset) * (*light).color_inverse_square_range.w >= 1.0;
}

// A light's settings Bevy's lights don't have, written into two numbers Bevy
// sends and leaves 0 (`light_settings.rs`), each less what every light has, so
// 0 for those that aren't set: x its Fade curve less 2 (0 too if it doesn't fade
// evenly), y its Shine less 1. Above them its Light groups (`lights_object`).
fn light_looks(light_id: u32) -> vec2<f32> {
    let packed = clusterable_objects.data[light_id].texture_index;
    return vec2<f32>(unpack2x16snorm(packed).x * 14.0, f32(extractBits(bitcast<i32>(packed), 16u, 13u)) / 4095.0);
}

// Whether light `light_id` shares a Light group with an object in `groups`
// (`groups_of`).
fn lights_object(light_id: u32, groups: u32) -> bool {
    return (((clusterable_objects.data[light_id].texture_index >> 29u) ^ EVERY_GROUPS) & groups) != 0u;
}

// What `1 - distance / range` (`left`) is raised to on top of the usual 2, for a
// light whose Fade curve is set: 1 for the others. Kept off 0, where a low
// curve's would be endless: Bevy's light is 0 there.
fn curved(left: f32, curve: f32) -> f32 {
    if curve == 0.0 {
        return 1.0;
    }
    return pow(max(left, 0.0001), curve);
}

// What Bevy's light is multiplied by at `position` for a light that fades evenly
// (told by a switch of Bevy's, see `spot` in `lighting.rs`), along its Fade
// curve (`curve`, from `light_looks`); 1 for the others. As `even_fade` there.
fn even_fade(light_id: u32, position: vec3<f32>, curve: f32) -> f32 {
    let light = &clusterable_objects.data[light_id];
    if ((*light).flags & POINT_LIGHT_FLAGS_AFFECTS_LIGHTMAPPED_MESH_DIFFUSE_BIT) != 0u {
        return 1.0;
    }
    let offset = position - (*light).position_radius.xyz;
    // Bevy's light stops growing 1 cm away.
    let share = max(dot(offset, offset), 0.0001) * (*light).color_inverse_square_range.w;
    let rest = (1.0 + sqrt(share)) * (1.0 + share);
    return 81.0 / 4.0 * share / (rest * rest) * curved(1.0 - sqrt(share), curve);
}

// Which way a spot light shines, as Bevy packs it: x and z, and y's sign.
fn spot_direction(light_id: u32) -> vec3<f32> {
    let light = &clusterable_objects.data[light_id];
    var spot_dir = vec3<f32>((*light).light_custom_data.x, 0.0, (*light).light_custom_data.y);
    spot_dir.y = sqrt(max(0.0, 1.0 - spot_dir.x * spot_dir.x - spot_dir.z * spot_dir.z));
    if ((*light).flags & POINT_LIGHT_FLAGS_SPOT_LIGHT_Y_NEGATIVE) != 0u {
        spot_dir.y = -spot_dir.y;
    }
    return spot_dir;
}

// Whether `position` is in a spot light's cone, so in its shadow map: Bevy's
// spot shadow lookup doesn't check, and a tube's end parts light places
// beside the middle spot's cone (a place outside it reads the map's edge).
// The cone's cosine is from what Bevy packs: offset = -cos(outer) * scale.
fn in_spot_cone(light_id: u32, position: vec3<f32>) -> bool {
    let light = &clusterable_objects.data[light_id];
    let cos_outer = -(*light).light_custom_data.w / (*light).light_custom_data.z;
    let offset = position - (*light).position_radius.xyz;
    return dot(spot_direction(light_id), normalize(offset)) >= cos_outer;
}

// The way off a surface along which shadows are looked up, so that it doesn't shadow
// itself: its normal `n`. With normals that aren't its own it's the way the face
// itself looks, on the side the light is at.
fn shadow_side(n: vec3<f32>, to_light: vec3<f32>) -> vec3<f32> {
#ifdef NOS_OTHER_NORMALS
    return face_normal * select(-1.0, 1.0, dot(face_normal, to_light) >= 0.0);
#else
    return n;
#endif
}

// The light whose shadow map shadows light `light_id`: its own if it casts
// shadows; for a part of a tube light (its tube's key as a negative shadow
// depth bias, `lighting::tube_shadow_key`), its tube's shadow light, found
// among the lights `first` to `end` of this part of the screen by that key
// (its radius), so the whole row is shadowed from its middle; else none.
// `shadow_from` is the last one's answer: the next part of the same tube gets
// it without searching again, which would cost as much as the light itself.
fn tube_shadow_of(light_id: u32, first: u32, end: u32, shadow_from: u32) -> u32 {
    let light = &clusterable_objects.data[light_id];
    if ((*light).flags & POINT_LIGHT_FLAGS_SHADOWS_ENABLED_BIT) != 0u {
        return light_id;
    }
    let key = -(*light).shadow_depth_bias;
    if key < 1.0 {
        return NO_SHADOW;
    }
    if shadow_from != NO_SHADOW && clusterable_objects.data[shadow_from].position_radius.w == key && is_tube_shadow(shadow_from) {
        return shadow_from;
    }
    for (var i = first; i < end; i = i + 1u) {
        let other = clustered_forward::get_clusterable_object_id(i);
        if is_tube_shadow(other) && clusterable_objects.data[other].position_radius.w == key {
            return other;
        }
    }
    return NO_SHADOW;
}

// Where each pixel starts looking around a soft shadow's edge, as an angle: in the
// pattern colours dither in, so its edge is as even as they are.
fn shadow_turn(in: NosVertexOutput) -> f32 {
    return bayer4(in.clip_position.xy) * 6.2831853;
}

// How far light `light_id`'s bulb reaches from its middle if its shadows have soft
// edges, else 0: written below 0 where Bevy has the size for its own
// (`light_settings.rs`). None with Shadow Quality Low, whose edges are hard.
fn soft_bulb(light_id: u32) -> f32 {
#ifdef SHADOW_FILTER_METHOD_HARDWARE_2X2
    return 0.0;
#else
    return -clusterable_objects.data[light_id].soft_shadow_size;
#endif
}

// How much of point light `light_id`'s light arrives at this pixel past what's in
// its way, 0 to 1.
fn point_shadow(light_id: u32, in: NosVertexOutput, n: vec3<f32>) -> f32 {
    let side = shadow_side(n, clusterable_objects.data[light_id].position_radius.xyz - in.world_position);
    let bulb = soft_bulb(light_id);
    if bulb > 0.0 {
        return soft_point_shadow(light_id, in.world_position, side, bulb, shadow_turn(in), metallic_roughness_sampler);
    }
    return shadows::fetch_point_shadow(light_id, vec4<f32>(in.world_position, 1.0), side);
}

// As `point_shadow`, of a spot light.
fn spot_shadow(light_id: u32, in: NosVertexOutput, n: vec3<f32>) -> f32 {
    let light = &clusterable_objects.data[light_id];
    let side = shadow_side(n, (*light).position_radius.xyz - in.world_position);
    let bulb = soft_bulb(light_id);
    if bulb > 0.0 {
        if !in_spot_cone(light_id, in.world_position) {
            // No light of its there to look up a shadow for.
            return 1.0;
        }
        return soft_spot_shadow(light_id, in.world_position, side, spot_direction(light_id), bulb, shadow_turn(in));
    }
    return shadows::fetch_spot_shadow(light_id, vec4<f32>(in.world_position, 1.0), side, (*light).shadow_map_near_z);
}

// What `light_settings.rs` adds to a light's Bounce for a Baked light, twice for a
// Both.
const BAKED_STEP: f32 = 16.0;

// 0 for a Dynamic light, 1 for a Baked, 2 for a Both (`light_settings.rs`).
fn baked_kind(light_id: u32) -> u32 {
    return u32(max(floor((clusterable_objects.data[light_id].pad + 8.0) / BAKED_STEP), 0.0));
}

// A light's Bounce less 1 (`light_settings.rs`).
fn bounce_less_one(light_id: u32) -> f32 {
    return clusterable_objects.data[light_id].pad - f32(baked_kind(light_id)) * BAKED_STEP;
}

// The cameras' usual exposure, which a lightmap's light has been through
// (`lightmap::baked_exposure`).
const BAKED_EXPOSURE: f32 = 0.001001907888464288;

// Where an object's lightmap is among Bevy's flags for its mesh, over its Light
// groups (`ON_LIGHTMAP_SHIFT` in `light_groups.rs`): whether it has one, then its page.
const MESH_ON_LIGHTMAP_BIT: u32 = 1u << 19u;
const MESH_LIGHTMAP_PAGE_SHIFT: u32 = 20u;

// Whether the surface has a lightmap.
fn lightmapped(in: NosVertexOutput) -> bool {
#ifdef VERTEX_UVS_B
    return (in.mesh_flags & MESH_ON_LIGHTMAP_BIT) != 0u;
#else
    return false;
#endif
}

// The Baked lights' light from the surface's lightmap, through the view's exposure:
// to multiply by the surface's colour. None without one.
fn lightmap_light(in: NosVertexOutput) -> vec3<f32> {
#ifdef VERTEX_UVS_B
    if !lightmapped(in) {
        return vec3<f32>(0.0);
    }
    let page = (in.mesh_flags >> MESH_LIGHTMAP_PAGE_SHIFT) & 255u;
    let light = textureSampleLevel(lightmap_pages, lightmap_sampler, in.uv_b, page, 0.0).rgb;
    return light * view.exposure / BAKED_EXPOSURE;
#else
    return vec3<f32>(0.0);
#endif
}

// The light probes' light on a surface at this pixel facing `n`, through the
// view's exposure as `lightmap_light`, to multiply by its colour; its alpha 1
// where there are probes, 0 where there are none or the surface has a lightmap
// (which has their light already). Just past every volume's edge, the nearest's
// edge probes, fading out over one probe spacing: what moves out of the grid
// isn't cut off from their light at once, and what's far outside (a level's
// woods past its Bake Bounds) doesn't take a room's light from the probes
// inside its walls. (Unreal clamps all the way, and expects its Lightmass
// Importance Volume round everything seen.)
fn light_probes_light(in: NosVertexOutput, n: vec3<f32>) -> vec4<f32> {
#ifdef IRRADIANCE_VOLUME
    if !lightmapped(in) {
        // The view's own list of volumes, not Bevy's clusters: in Bevy 0.16.1 a
        // cluster counts its irradiance volumes but lists none of them (only
        // lights and decals are given an index), so `query_light_probe` reads a
        // light's index as a volume's. Recheck on upgrading Bevy: go back to
        // `query_light_probe` once clusters list them.
        var nearest = -1;
        var nearest_at = vec3<f32>(0.0);
        var nearest_off = 3.4e38;
        for (var i = 0; i < light_probes.irradiance_volume_count; i = i + 1) {
            let volume = light_probes.irradiance_volumes[i];
            let light_from_world = transpose_affine_matrix(volume.light_from_world_transposed);
            let at = (light_from_world * vec4<f32>(in.world_position, 1.0)).xyz;
            let off = max(max(abs(at.x), abs(at.y)), abs(at.z));
            if off <= 0.5 {
                return vec4<f32>(probe_light(volume.cubemap_index, at, n) * volume.intensity * view.exposure / BAKED_EXPOSURE, 1.0);
            }
            if off < nearest_off {
                nearest = i;
                nearest_at = at;
                nearest_off = off;
            }
        }
        if nearest >= 0 {
            let volume = light_probes.irradiance_volumes[nearest];
            let at = clamp(nearest_at, vec3<f32>(-0.5), vec3<f32>(0.5));
            // How many probe spacings past the edge, along the furthest way out.
            let past = max(abs(nearest_at) - vec3<f32>(0.5), vec3<f32>(0.0)) * probe_counts(volume.cubemap_index);
            let fade = clamp(1.0 - max(max(past.x, past.y), past.z), 0.0, 1.0);
            if fade > 0.0 {
                return vec4<f32>(probe_light(volume.cubemap_index, at, n) * volume.intensity * fade * view.exposure / BAKED_EXPOSURE, 1.0);
            }
        }
    }
#endif
    return vec4<f32>(0.0);
}

// The Lightmap Texels view mode's colour: how many texels a metre the surface's
// lightmap has against the project's (`material.surface.w`), from blue (half or
// fewer) through green (as many) to red (twice or more), its texels a check
// pattern; grey without a lightmap. The texels to a metre come from how fast
// both change across the screen, so they're right from any side.
fn lightmap_texels_color(in: NosVertexOutput) -> vec3<f32> {
#ifdef PER_PIXEL
#ifdef VERTEX_UVS_B
    let side = vec2<f32>(textureDimensions(lightmap_pages).xy);
    let texel = in.uv_b * side;
    let dx = dpdx(texel);
    let dy = dpdy(texel);
    let on_page = abs(dx.x * dy.y - dx.y * dy.x);
    let in_world = length(cross(dpdx(in.world_position), dpdy(in.world_position)));
    if lightmapped(in) {
        let per_metre = sqrt(on_page / max(in_world, 1e-12));
        let share = clamp(log2(per_metre / max(material.surface.w, 1e-3)), -1.0, 1.0);
        let fewer = mix(vec3<f32>(0.0, 0.6, 0.1), vec3<f32>(0.05, 0.15, 0.9), max(-share, 0.0));
        let colour = mix(fewer, vec3<f32>(0.9, 0.08, 0.05), max(share, 0.0));
        let check = (u32(floor(texel.x)) + u32(floor(texel.y))) % 2u;
        return colour * select(1.0, 0.7, check == 1u);
    }
#endif
#endif
    return vec3<f32>(0.3);
}

#ifdef IRRADIANCE_VOLUME
// How many probes a volume's grid has each way (its texture holds each probe's
// six ways: x as they are, y twice, z three times).
fn probe_counts(index: i32) -> vec3<f32> {
#ifdef MULTIPLE_LIGHT_PROBES_IN_ARRAY
    let texture = probe_textures[index];
#else
    let texture = probe_texture;
#endif
    return vec3<f32>(textureDimensions(texture) / vec3<u32>(1u, 2u, 3u));
}

// The light in volume `index`'s texture at `at` (inside its unit cube) for a
// surface facing `n`, as Bevy's `irradiance_volume_light` reads it: a texel
// row per way, the negative ways in the lower half, blended by how much the
// surface faces each (Valve's ambient cube).
fn probe_light(index: i32, at: vec3<f32>, n: vec3<f32>) -> vec3<f32> {
#ifdef MULTIPLE_LIGHT_PROBES_IN_ARRAY
    let texture = probe_textures[index];
#else
    let texture = probe_texture;
#endif
    let atlas = vec3<f32>(textureDimensions(texture));
    let probes = vec3<f32>(textureDimensions(texture) / vec3<u32>(1u, 2u, 3u));
    let uvw = clamp((at + 0.5) * probes, vec3<f32>(0.5), probes - vec3<f32>(0.5)) / atlas;
    let lower = select(vec3<f32>(0.0), vec3<f32>(0.5), n < vec3<f32>(0.0));
    let x = textureSampleLevel(texture, irradiance_volume_sampler, uvw + vec3<f32>(0.0, lower.x, 0.0), 0.0).rgb;
    let y = textureSampleLevel(texture, irradiance_volume_sampler, uvw + vec3<f32>(0.0, lower.y, 1.0 / 3.0), 0.0).rgb;
    let z = textureSampleLevel(texture, irradiance_volume_sampler, uvw + vec3<f32>(0.0, lower.z, 2.0 / 3.0), 0.0).rgb;
    let nn = n * n;
    return x * nn.x + y * nn.y + z * nn.z;
}
#endif

// How much of a light's diffuse light a surface (`on_lightmap`: with a lightmap)
// takes from it in real time: none of a Baked light's on a surface with a lightmap
// (it's in the lightmap: -1, left out altogether), none of a Both light's (only its
// shiny spots), all of the rest.
fn real_time_share(light_id: u32, on_lightmap: bool) -> f32 {
    if !on_lightmap {
        return 1.0;
    }
    let kind = baked_kind(light_id);
    if kind == 1u {
        return -1.0;
    }
    return select(1.0, 0.0, kind == 2u);
}

// Bevy's `point_light` (for a surface with no clear coat), with its shiny spot
// times its Shine (`shine`, less 1, from `light_looks`): in one go, so a light's
// Shine costs next to nothing. `matte`: how much of its diffuse light is taken
// (`real_time_share`). Recheck when Bevy is upgraded.
fn shone_point(light_id: u32, input: ptr<function, lighting::LightingInput>, shine: f32, matte: f32) -> vec3<f32> {
    let N = (*input).layers[lighting::LAYER_BASE].N;
    let V = (*input).V;
    let light = &clusterable_objects.data[light_id];
    let light_to_frag = (*light).position_radius.xyz - (*input).P;
    let L = normalize(light_to_frag);
    let attenuation = lighting::getDistanceAttenuation(dot(light_to_frag, light_to_frag), (*light).color_inverse_square_range.w);

    let towards_spot = lighting::compute_specular_layer_values_for_point_light(input, lighting::LAYER_BASE, V, light_to_frag, (*light).position_radius.w);
    var specular_input = lighting::derive_lighting_input(N, V, towards_spot.xyz);
    let spot = lighting::specular(input, &specular_input, towards_spot.w) * (1.0 + shine);

    var derived = lighting::derive_lighting_input(N, V, L);
    let diffuse = (*input).diffuse_color * lighting::Fd_Burley(input, &derived) * matte;
    return (diffuse + spot) * (*light).color_inverse_square_range.rgb * (attenuation * derived.NdotL);
}

// As Bevy's `spot_light`: `shone_point` in its cone.
fn shone_spot(light_id: u32, input: ptr<function, lighting::LightingInput>, shine: f32, matte: f32) -> vec3<f32> {
    let light = &clusterable_objects.data[light_id];
    let cone = saturate(dot(spot_direction(light_id), normalize((*input).P - (*light).position_radius.xyz)) * (*light).light_custom_data.z + (*light).light_custom_data.w);
    return shone_point(light_id, input, shine, matte) * (cone * cone);
}

#ifdef NOS_OWN_LIGHT
// As AMBIENT_SHARE in `lighting.rs`.
const AMBIENT_SHARE: f32 = 0.452;

// A surface lit by the material's own light alone, with Bevy's functions: as its
// `directional_light` and `ambient_light` would, the strengths as the level's sun and
// ambient light have them (`lighting::sun_lux`, `ambient_brightness`), the camera's
// exposure having nothing to do with it.
fn own_light(input: ptr<function, lighting::LightingInput>) -> vec3<f32> {
    let layer = (*input).layers[lighting::LAYER_BASE];
    var towards = lighting::derive_lighting_input(layer.N, (*input).V, towards_sun());
    let direct = ((*input).diffuse_color * lighting::Fd_Burley(input, &towards) + lighting::specular(input, &towards, 1.0)) * towards.NdotL * 3.14159265;
    let matte = lighting::EnvBRDFApprox((*input).diffuse_color, lighting::F_AB(1.0, layer.NdotV));
    let shiny = lighting::EnvBRDFApprox((*input).F0_, (*input).F_ab) * saturate(dot((*input).F0_, vec3<f32>(50.0 * 0.33)));
    return direct * sun_light() + (matte + shiny) * ambient_light() / AMBIENT_SHARE;
}
#endif

// The surface of colour `surface` lit at this pixel by Bevy's real-time lights
// and ambient light (already through the camera's exposure), with a share of
// each point light bounced back from the room. As Bevy's `apply_pbr_lighting`
// for an opaque surface with no clear coat, using its functions, but each
// light is darkened by the shadow map `tube_shadow_of` gives it.
fn lit_per_pixel(in: NosVertexOutput, surface: vec3<f32>) -> vec3<f32> {
    // glTF: the material's own times its map's (Blender writes a factor of 1
    // when a map is plugged in).
#ifdef NOS_GRAPH
    // Its blocks' texture is there: no map, the material's own.
    var rough_metal = vec4<f32>(1.0);
#else
    var rough_metal = textureSample(metallic_roughness_texture, metallic_roughness_sampler, in.uv);
#endif
#ifdef NOS_LAYERS
    // The maps are the surface's own texture's: what's painted over it is as
    // rough as the material, not metal, and flat.
    let shares = layer_shares(in);
    let own_share = 1.0 - shares.r - shares.g - shares.b;
    rough_metal = mix(vec4<f32>(1.0, 1.0, 0.0, 1.0), rough_metal, own_share);
#endif
    let perceptual_roughness = material.surface.x * rough_metal.g;
    let metallic = material.surface.y * rough_metal.b;
    let world_position = vec4<f32>(in.world_position, 1.0);
    // The mesh's own normal: what shadow maps are read along.
    let n = turned(normalize(in.normal));
    var N = n;
#ifdef NOS_NORMAL_MAP
#ifdef VERTEX_TANGENTS
    // As Bevy's own: the mikktspace way, the exact inverse of how Blender bakes
    // them, so the normal isn't normalised again before.
    let tbn = pbr_functions::calculate_tbn_mikktspace(in.normal, in.tangent);
    var facing = textureSample(normal_texture, normal_sampler, in.uv).rgb;
#ifdef NOS_LAYERS
    facing = mix(vec3<f32>(0.5, 0.5, 1.0), facing, own_share);
#endif
    N = turned(pbr_functions::apply_normal_mapping(0u, tbn, false, true, facing));
#endif
#endif
    let is_orthographic = view.clip_from_view[3].w == 1.0;
    let V = pbr_functions::calculate_view(world_position, is_orthographic);
    let NdotV = max(dot(N, V), 0.0001);
    let diffuse_color = pbr_functions::calculate_diffuse_color(surface, metallic, 0.0, 0.0);
    let F0 = pbr_functions::calculate_F0(surface, metallic, vec3<f32>(0.5));

    var input: lighting::LightingInput;
    input.layers[lighting::LAYER_BASE].NdotV = NdotV;
    input.layers[lighting::LAYER_BASE].N = N;
    input.layers[lighting::LAYER_BASE].R = reflect(-V, N);
    input.layers[lighting::LAYER_BASE].perceptual_roughness = perceptual_roughness;
    input.layers[lighting::LAYER_BASE].roughness = lighting::perceptualRoughnessToRoughness(perceptual_roughness);
    input.P = in.world_position;
    input.V = V;
    input.diffuse_color = diffuse_color;
    input.F0_ = F0;
    input.F_ab = lighting::F_AB(perceptual_roughness, NdotV);

#ifdef NOS_OWN_LIGHT
    return own_light(&input);
#else
    // Shadows fall on it unless the mesh says otherwise.
    let receives = (in.mesh_flags & MESH_FLAGS_SHADOW_RECEIVER_BIT) != 0u;
    let groups = groups_of(in.mesh_flags);
    let view_z = view_depth(in);
    let ranges = lights_near(in);
    let on_lightmap = lightmapped(in);
    // Where there are light probes, the light Baked and Both lights give back
    // is in them.
    let probes = light_probes_light(in, N);
    let in_probes = probes.a > 0.5;
    var direct = vec3<f32>(0.0);
    var bounced = vec3<f32>(0.0);
    // A tube's parts come one after another: its shadow is read once.
    var shadow_from = NO_SHADOW;
    var shadow = 1.0;
    let first_point = ranges.first_point_light_index_offset;
    let first_spot = ranges.first_spot_light_index_offset;
    for (var i = first_point; i < first_spot; i = i + 1u) {
        let light_id = clustered_forward::get_clusterable_object_id(i);
        let matte = real_time_share(light_id, on_lightmap);
        if is_tube_shadow(light_id) || !lights_object(light_id, groups) || out_of_reach(light_id, in.world_position) || matte < 0.0 {
            continue;
        }
        var lit = 1.0;
        if receives {
            let caster = tube_shadow_of(light_id, first_point, first_spot, shadow_from);
            if caster != NO_SHADOW {
                if caster != shadow_from {
                    shadow = point_shadow(caster, in, n);
                    shadow_from = caster;
                }
                lit = shadow;
            }
        }
        let looks = light_looks(light_id);
        direct = direct + shone_point(light_id, &input, looks.y, matte) * lit * even_fade(light_id, in.world_position, looks.x);
        let back = select(matte, 0.0, in_probes && baked_kind(light_id) != 0u);
        bounced = bounced + bounced_from(light_id, in.world_position, looks.x) * lit * back;
    }
    shadow_from = NO_SHADOW;
    let end_spot = ranges.first_reflection_probe_index_offset;
    for (var i = first_spot; i < end_spot; i = i + 1u) {
        let light_id = clustered_forward::get_clusterable_object_id(i);
        let matte = real_time_share(light_id, on_lightmap);
        if is_tube_shadow(light_id) || !lights_object(light_id, groups) || out_of_reach(light_id, in.world_position) || matte < 0.0 {
            continue;
        }
        var lit = 1.0;
        if receives {
            var caster = tube_shadow_of(light_id, first_spot, end_spot, shadow_from);
            // A tube's part beside its middle's cone: unshadowed there.
            if caster != NO_SHADOW && caster != light_id && !in_spot_cone(caster, in.world_position) {
                caster = NO_SHADOW;
            }
            if caster != NO_SHADOW {
                if caster != shadow_from {
                    shadow = spot_shadow(caster, in, n);
                    shadow_from = caster;
                }
                lit = shadow;
            }
        }
        let looks = light_looks(light_id);
        direct = direct + shone_spot(light_id, &input, looks.y, matte) * lit * even_fade(light_id, in.world_position, looks.x);
    }
    for (var i = 0u; i < lights.n_directional_lights; i = i + 1u) {
        var lit = 1.0;
        let flags = lights.directional_lights[i].flags;
        if receives && (flags & DIRECTIONAL_LIGHT_FLAGS_SHADOWS_ENABLED_BIT) != 0u {
            lit = mix(shadows::fetch_directional_shadow(i, world_position, shadow_side(n, lights.directional_lights[i].direction_to_light), view_z), 1.0, past_shadows(i, view_z));
        }
        // A sun whose light is baked gives what has a lightmap only its shiny
        // spots (`lighting::SunInLightmaps`).
        let matte = !on_lightmap || (flags & DIRECTIONAL_LIGHT_FLAGS_AFFECTS_LIGHTMAPPED_MESH_DIFFUSE_BIT) != 0u;
        direct = direct + lighting::directional_light(i, &input, matte) * lit;
    }
    let arrives = from_all_around(in);
    let indirect = pbr_ambient::ambient_light(world_position, N, V, NdotV, diffuse_color, F0, perceptual_roughness, vec3<f32>(1.0));
    let diffuse = surface * (1.0 - metallic);
    return view.exposure * (direct + indirect * arrives) + diffuse * bounced * arrives * (material.surface.z * 81.0 / 4.0 / 3.14159265) * view.exposure
        + diffuse_color * (lightmap_light(in) + probes.rgb * arrives);
#endif
}

// How much of the light that comes from all around arrives at this pixel, 0 to
// 1: less in corners and where things touch (`ambient_occlusion.wgsl`). A
// see-through surface isn't in that picture: what's behind it is.
fn from_all_around(in: NosVertexOutput) -> f32 {
#ifdef SCREEN_SPACE_AMBIENT_OCCLUSION
    if (material.flags & FLAG_SEE_THROUGH) == 0u {
        let pixel = vec2<i32>(in.clip_position.xy - view.viewport.xy);
        let arrives = textureLoad(screen_space_ambient_occlusion_texture, pixel, 0).r;
        // Never 0 once drawn: not ready yet.
        return select(arrives, 1.0, arrives <= 0.0);
    }
#endif
    return 1.0;
}

// The volumetric fog between the eye and this pixel; none in a view without.
fn volumetric_fog(in: NosVertexOutput) -> vec4<f32> {
    let uv = (in.clip_position.xy - view.viewport.xy) / view.viewport.zw;
    let away = distance(in.world_position, view.world_position);
    return fog_at(view_transmission_texture, view_transmission_sampler, uv, away);
}

// How far a pixel is past the sun's shadows: 0 up to nine tenths of the way to
// where its last shadow map ends, 1 there, so they fade out instead of being
// cut off along a line (Unreal: Distance Fadeout Fraction).
fn past_shadows(light_id: u32, view_z: f32) -> f32 {
    let light = &lights.directional_lights[light_id];
    let end = (*light).cascades[(*light).num_cascades - 1u].far_bound;
    return smoothstep(0.9 * end, end, -view_z);
}

// How far in front of the camera this pixel is, as Bevy's clusters count it.
fn view_depth(in: NosVertexOutput) -> f32 {
    return dot(vec4<f32>(
        view.view_from_world[0].z,
        view.view_from_world[1].z,
        view.view_from_world[2].z,
        view.view_from_world[3].z,
    ), vec4<f32>(in.world_position, 1.0));
}

// The real-time lights reaching this part of the screen: what each of its
// pixels works out.
fn lights_near(in: NosVertexOutput) -> clustered_forward::ClusterableObjectIndexRanges {
    let is_orthographic = view.clip_from_view[3].w == 1.0;
    let cluster = clustered_forward::fragment_cluster_index(in.clip_position.xy, view_depth(in), is_orthographic);
    return clustered_forward::unpack_clusterable_object_index_ranges(cluster);
}

// How many real-time lights reach this part of the screen and light this object
// (tube lights' shadow lights, which give none, left out).
fn lights_here(in: NosVertexOutput) -> u32 {
    let ranges = lights_near(in);
    let groups = groups_of(in.mesh_flags);
    var count = 0u;
    for (var i = ranges.first_point_light_index_offset; i < ranges.first_reflection_probe_index_offset; i = i + 1u) {
        let light_id = clustered_forward::get_clusterable_object_id(i);
        if !is_tube_shadow(light_id) && lights_object(light_id, groups) {
            count = count + 1u;
        }
    }
    return count;
}

// Light bounced back from the room by point light `light_id`, whichever way
// the surface at `at` faces, before its share (material.surface.z) and the
// surface's diffuse colour: what a surface facing one of ours gets, fading as
// ours do, (1 - d / range)². Stands in for the bounce per-vertex lighting
// bakes. Mirrors `lighting::bounced_light`: ours a third of the way out is 4/9
// of its intensity, Bevy's there is colour / (π (range / 3)²) through the
// exposure, 81/4, which `lit_per_pixel` applies. Darkened by the light's
// shadow there, so it stays in its room (in its shadow there's none either).
// Times the light's Bounce, which Bevy's `pad` holds less 1 (`light_settings.rs`),
// and along its Fade `curve` if it fades evenly.
fn bounced_from(light_id: u32, at: vec3<f32>, curve: f32) -> vec3<f32> {
    let light = &clusterable_objects.data[light_id];
    let inverse_square_range = (*light).color_inverse_square_range.w;
    let distance = length((*light).position_radius.xyz - at);
    let fade = max(1.0 - distance * sqrt(inverse_square_range), 0.0);
    return (*light).color_inverse_square_range.rgb * fade * fade * inverse_square_range * curved(fade, curve) * (1.0 + bounce_less_one(light_id));
}
#endif

@fragment
#ifdef NOS_TURN_BACKS
fn fragment(in: NosVertexOutput, @builtin(front_facing) is_front: bool) -> @location(0) vec4<f32> {
    // Towards the view, as screens count down.
    let facing = normalize(cross(dpdy(in.world_position), dpdx(in.world_position)));
    seen_back = select(facing, vec3<f32>(0.0), is_front);
#else
fn fragment(in: NosVertexOutput) -> @location(0) vec4<f32> {
#endif
#ifdef PER_PIXEL
#ifdef NOS_OTHER_NORMALS
    face_normal = normalize(cross(dpdy(in.world_position), dpdx(in.world_position)));
#endif
#endif
    let mode = draw_mode();
    if mode == DRAW_WIREFRAME || (mode == DRAW_COLLISION && in.light.a < 0.5) {
        discard; // only the edges, drawn after; nothing that isn't solid
    }
#ifdef VISIBILITY_RANGE_DITHER
    if f32(in.gone) > bayer4(in.clip_position.xy) * 16.0 {
        discard;
    }
#endif
    var tex = textureSample(base_texture, base_sampler, in.uv);
#ifdef NOS_LAYERS
    tex = vec4<f32>(with_layers(tex.rgb, layer_shares(in), in.mesh_uv), tex.a);
#endif
    var color = tex * material.base_color;
#ifdef NOS_GRAPH
    // Built from blocks: what they make, still tinted by its own colour (an object's
    // tint). Its alpha: Cut-out's where it's cut out, else See-through's.
    let blocks = nos_graph_surface(in);
    var solid = blocks.see_through;
    if (material.flags & FLAG_ALPHA_MASK) != 0u {
        solid = blocks.cut_out;
    }
    color = vec4<f32>(blocks.colour, solid) * material.base_color;
#endif
    // Modes that show something other than the surface's colours.
    if mode >= DRAW_LIGHTING_ONLY {
        color = vec4<f32>(1.0, 1.0, 1.0, color.a);
    }
    var light = in.light;
#ifdef NOS_TURN_BACKS
#ifndef PER_PIXEL
    // As `turned`: only as much of the back's light as the normal is across the face.
    light = vec4<f32>(mix(light.rgb, in.back_light, clamp(-dot(normalize(in.normal), seen_back), 0.0, 1.0)), light.a);
#endif
#endif
    if mode == DRAW_COLLISION {
        light.a = 1.0;
        color.a = 1.0;
    }
    var shaded = color.rgb * min(light.rgb + spot_light(in), vec3<f32>(2.0));
    if mode == DRAW_LIGHTMAP_TEXELS {
        // Lightmaps are per pixel's (below).
        shaded = vec3<f32>(0.3);
    }
    var fog = in.fog;
#ifdef PER_PIXEL
    if (material.flags & FLAG_UNLIT) == 0u {
        if mode == DRAW_LIT || mode == DRAW_LIT_WIREFRAME || mode == DRAW_LIGHTING_ONLY {
            shaded = lit_per_pixel(in, color.rgb * in.tint);
        } else if mode == DRAW_LIGHT_COMPLEXITY {
            shaded = complexity_color(lights_here(in));
        } else if mode == DRAW_BAKED_LIGHTING && lightmapped(in) {
            shaded = color.rgb * min(lightmap_light(in), vec3<f32>(2.0));
        } else if mode == DRAW_BAKED_LIGHTING {
            let probes = light_probes_light(in, turned(normalize(in.normal)));
            if probes.a > 0.5 {
                shaded = color.rgb * min(probes.rgb, vec3<f32>(2.0));
            }
        }
    }
    if mode == DRAW_LIGHTMAP_TEXELS {
        shaded = lightmap_texels_color(in);
    }
    fog = distance_fog(in.world_position);
#endif
#ifdef NOS_GRAPH
    // Its glow, whatever the light: in the modes that show colours.
    if mode < DRAW_LIGHTING_ONLY {
        shaded = shaded + blocks.glow;
    }
#endif
    color = vec4<f32>(shaded, color.a * light.a);

    if (material.flags & FLAG_ALPHA_MASK) != 0u && color.a < 0.5 {
        discard;
    }

#ifdef PER_PIXEL
    // The volumetric fog in front of it: rgb the light it sends, a how much it
    // hides. The distance fog only adds what it hides more, so fog isn't counted
    // twice.
    let in_front = volumetric_fog(in);
    let hidden = max(fog, in_front.a);
    if in_front.a > 0.0 && (material.flags & FLAG_ADD) == 0u {
        color = vec4<f32>(color.rgb * (1.0 - hidden) + fog_colour().rgb * (hidden - in_front.a) + in_front.rgb, color.a);
        fog = 0.0;
    } else {
        fog = hidden;
    }
#endif
    if (material.flags & FLAG_ADD) != 0u {
        // In fog there's less to add; alpha 0 keeps all of what's behind.
        color = vec4<f32>(color.rgb * color.a * (1.0 - fog), 0.0);
    } else {
        color = vec4<f32>(mix(color.rgb, fog_colour().rgb, fog), color.a);
    }

#ifdef HIGH_RANGE
    color = vec4<f32>(clamp(color.rgb, vec3<f32>(0.0), vec3<f32>(MOST_LIGHT)), color.a);
#else
    if material.color_levels > 0.0 {
        var threshold = 0.5;
        if material.dither > 0.5 {
            threshold = bayer4(in.clip_position.xy);
        }
        // Quantise in (approximate) sRGB space so dark tones band like the
        // real hardware rather than crushing to black.
        var srgb = pow(max(color.rgb, vec3<f32>(0.0, 0.0, 0.0)), vec3<f32>(1.0 / 2.2));
        srgb = floor(srgb * material.color_levels + threshold) / material.color_levels;
        color = vec4<f32>(pow(clamp(srgb, vec3<f32>(0.0), vec3<f32>(1.0)), vec3<f32>(2.2)), color.a);
    }
#endif
#ifdef NOS_OWN_LIGHT
    // Its picture is laid over another: solid where the surface is, whatever its
    // texture's alpha says.
    if (material.flags & FLAG_SEE_THROUGH) == 0u {
        color.a = 1.0;
    }
#endif
    return color;
}
