// The shadow of a cut-out (a masked `NosMaterial`: leaves, a fence, a torn
// curtain) when lit per pixel: Bevy draws shadow maps with its own vertex
// shader and, for surfaces that may leave holes, this fragment shader, which
// leaves out what the surface itself leaves out (`nos_vertex_lit.wgsl`'s
// FLAG_ALPHA_MASK: its texture's alpha times its colour's and its vertex
// colour's below one half), so light passes through the holes. Solid surfaces
// don't run it (only when Bevy must write the depth itself, for the sun's
// shadow on graphics cards that can't keep it).
//
// The same before a view with ambient occlusion is drawn (`ambient_occlusion.rs`):
// its depth, and for every solid surface (NORMAL_PREPASS) which way it faces.
//
// What sways in the wind (NOS_SWAY) has its corners placed here too, as Bevy's
// vertex shader would leave it at rest (`NosMaterial::specialize`).
//
// A cut-out built from blocks (NOS_GRAPH) leaves out what their Cut-out does: this
// shader with their function in it (`render::graph_prepass_source`). In a shadow map
// the view is the light's: Camera Distance and Facing Camera are then from the light.

#import bevy_pbr::prepass_io::{VertexOutput, FragmentOutput}
#import bevy_render::globals::Globals
#ifdef NOS_SWAY
#import bevy_pbr::{
    prepass_io::Vertex,
    mesh_functions,
    view_transformations::position_world_to_clip,
}
#ifdef SKINNED
#import bevy_pbr::skinning
#endif
#import nos::wind::swayed
#endif

const FLAG_ALPHA_MASK: u32 = 4u;

// Must match `nos_vertex_lit.wgsl`'s (a test checks).
struct NosMaterial {
    base_color: vec4<f32>,
    // Lit per pixel: x roughness, y metalness, z the share of each point light
    // bounced back from the room.
    surface: vec4<f32>,
    ambient: vec4<f32>,
    // xyz: unit vector pointing TOWARDS the sun, w: the spot light's Light groups
    sun_dir: vec4<f32>,
    sun_color: vec4<f32>,
    // rgb: the fog's colour, a: the height it thins out from
    fog_color: vec4<f32>,
    // x: start, y: end, z: how much it hides at most, 0 for no fog, w: how fast
    // it thins out higher up, a metre (0 as thick at every height)
    fog_params: vec4<f32>,
    // xy: how often the texture repeats, zw: how far it moves per second
    tiling: vec4<f32>,
    // xyz: world position, w: range
    point_pos: array<vec4<f32>, 8>,
    // rgb: colour * intensity, w: its Light groups
    point_color: array<vec4<f32>, 8>,
    // xyz: from the middle of a tube light to its end, w: its Fade curve
    point_axis: array<vec4<f32>, 8>,
    // xyz: direction a spot light shines, w: cosine of its edge, below -1 for none
    point_dir: array<vec4<f32>, 8>,
    // xyz: world position, w: range
    spot_pos: vec4<f32>,
    // xyz: direction it shines, w: cosine of the cone's edge
    spot_dir: vec4<f32>,
    // rgb: colour * intensity, w: its Fade curve, 0 for no spot light
    spot_color: vec4<f32>,
    light_count: u32,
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

@group(2) @binding(100) var<uniform> material: NosMaterial;
@group(2) @binding(101) var base_texture: texture_2d<f32>;
@group(2) @binding(102) var base_sampler: sampler;
// The prepass's own place for them (the main pass has them at 11).
@group(0) @binding(1) var<uniform> globals: Globals;

#ifdef NOS_GRAPH
#import bevy_render::view::View
@group(0) @binding(0) var<uniform> view: View;
// Its blocks' other textures (`nos_vertex_lit.wgsl`'s, where a model's maps go).
@group(2) @binding(103) var normal_texture: texture_2d<f32>;
@group(2) @binding(105) var metallic_roughness_texture: texture_2d<f32>;
// What its blocks read, as the main pass gives it them.
struct NosVertexOutput {
    uv: vec2<f32>,
    world_position: vec3<f32>,
    normal: vec3<f32>,
    graph_colour: vec4<f32>,
};
// GRAPH CODE START
// (`nos_vertex_lit.wgsl`'s GRAPH INPUTS and the blocks' function, put in here.)
// GRAPH CODE END
#endif

#ifdef NOS_SWAY
// Bevy's (`prepass.wgsl`), with the corners where the wind has moved them: the
// same steps as in `nos_vertex_lit.wgsl`, so to the last bit the same places.
@vertex
#ifdef NOS_PAINTED
fn vertex(vertex: Vertex, @location(8) painted: vec4<f32>) -> VertexOutput {
#else
fn vertex(vertex: Vertex) -> VertexOutput {
#endif
    var out: VertexOutput;
#ifdef SKINNED
    let world_from_local = skinning::skin_model(vertex.joint_indices, vertex.joint_weights, vertex.instance_index);
#else
    let world_from_local = mesh_functions::get_world_from_local(vertex.instance_index);
#endif
    let at_rest = mesh_functions::mesh_position_local_to_world(world_from_local, vec4<f32>(vertex.position, 1.0));
#ifdef NOS_SWAY_PAINTED
    let share = painted.r;
#else
    let share = -1.0;
#endif
    let world_position = vec4<f32>(swayed(at_rest.xyz, material.sway, material.sway_held, mesh_functions::get_world_from_local(vertex.instance_index), share), 1.0);
    out.world_position = world_position;
    out.position = position_world_to_clip(world_position.xyz);
#ifdef UNCLIPPED_DEPTH_ORTHO_EMULATION
    out.unclipped_depth = out.position.z;
    out.position.z = min(out.position.z, 1.0);
#endif
#ifdef VERTEX_UVS_A
    out.uv = vertex.uv;
#endif
#ifdef VERTEX_UVS_B
    out.uv_b = vertex.uv_b;
#endif
#ifdef NORMAL_PREPASS_OR_DEFERRED_PREPASS
#ifdef VERTEX_NORMALS
#ifdef SKINNED
    out.world_normal = skinning::skin_normals(world_from_local, vertex.normal);
#else
    out.world_normal = mesh_functions::mesh_normal_local_to_world(vertex.normal, vertex.instance_index);
#endif
#endif
#ifdef VERTEX_TANGENTS
    out.world_tangent = mesh_functions::mesh_tangent_local_to_world(world_from_local, vertex.tangent, vertex.instance_index);
#endif
#endif
#ifdef VERTEX_COLORS
    out.color = vertex.color;
#endif
#ifdef VERTEX_OUTPUT_INSTANCE_INDEX
    out.instance_index = vertex.instance_index;
#endif
#ifdef VISIBILITY_RANGE_DITHER
    out.visibility_range_dither =
        mesh_functions::get_visibility_range_dither_level(vertex.instance_index, mesh_functions::get_world_from_local(vertex.instance_index)[3]);
#endif
    return out;
}
#endif

// Whether the surface is there at this pixel, as the main pass draws it.
fn solid_here(in: VertexOutput) -> bool {
    if (material.flags & FLAG_ALPHA_MASK) == 0u {
        return true;
    }
#ifdef NOS_GRAPH
    // Built from blocks: where their Cut-out is under a half, as the main pass.
    var blocks_in: NosVertexOutput;
    blocks_in.uv = vec2<f32>(0.0);
#ifdef VERTEX_UVS_A
    blocks_in.uv = in.uv;
#endif
    blocks_in.world_position = in.world_position.xyz;
    // The face's own way (which way round doesn't matter to Facing Camera).
    blocks_in.normal = normalize(cross(dpdy(in.world_position.xyz), dpdx(in.world_position.xyz)));
    blocks_in.graph_colour = vec4<f32>(1.0);
#ifdef VERTEX_COLORS
    blocks_in.graph_colour = in.color;
#endif
    return nos_graph_surface(blocks_in).cut_out * material.base_color.a >= 0.5;
#else
    var uv = vec2<f32>(0.0);
#ifdef VERTEX_UVS_A
    uv = in.uv * material.tiling.xy + fract(material.tiling.zw * globals.time);
#endif
    var alpha = textureSample(base_texture, base_sampler, uv).a * material.base_color.a;
#ifdef VERTEX_COLORS
    alpha = alpha * in.color.a;
#endif
    return alpha >= 0.5;
#endif
}

#ifdef VISIBILITY_RANGE_DITHER
// As `nos_vertex_lit.wgsl`'s (a test checks).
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
#endif

#ifdef PREPASS_FRAGMENT
@fragment
fn fragment(in: VertexOutput) -> FragmentOutput {
#ifdef NORMAL_PREPASS
    // The triangle's own way, not the smoothed one: ambient occlusion looks at
    // the shape as it is, and a low-poly one's smoothed normals would darken it
    // in the middle of its faces. Towards the view, as screens count down.
    let facing = normalize(cross(dpdy(in.world_position.xyz), dpdx(in.world_position.xyz)));
#endif
#ifdef MAY_DISCARD
    if !solid_here(in) {
        discard;
    }
#endif
#ifdef VISIBILITY_RANGE_DITHER
    // Fading out with distance: where the surface isn't drawn.
    if f32(in.visibility_range_dither) > bayer4(in.position.xy) * 16.0 {
        discard;
    }
#endif
    var out: FragmentOutput;
#ifdef UNCLIPPED_DEPTH_ORTHO_EMULATION
    out.frag_depth = in.unclipped_depth;
#endif
#ifdef NORMAL_PREPASS
    out.normal = vec4<f32>(facing * 0.5 + vec3<f32>(0.5), 1.0);
#endif
    return out;
}
#else
@fragment
fn fragment(in: VertexOutput) {
#ifdef MAY_DISCARD
    if !solid_here(in) {
        discard;
    }
#endif
}
#endif
