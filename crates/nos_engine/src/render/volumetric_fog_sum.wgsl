// Volumetric fog's other steps (see `volumetric_fog.rs`): `add_up` adds the
// cells' light (`volumetric_fog.wgsl`) up from the eye outwards, so a surface
// only reads one place (`volumetric_fog_grid.wgsl`); `behind` draws all of it
// over what's behind every surface: the sky, or the view's background.

#import bevy_core_pipeline::fullscreen_vertex_shader::FullscreenVertexOutput
#import nos::volumetric_fog::{FogGrid, fog_at, slice_start, tile_corner, written_grid}

// As in `volumetric_fog.wgsl`.
struct Fog {
    columns: u32,
    lines: u32,
    slices: u32,
    across: u32,
    reach: f32,
    density: f32,
    brightness: f32,
    scattering: f32,
    viewport: vec4<f32>,
    samples: u32,
    sun_glow: f32,
    // Times the light probes' light.
    baked_glow: f32,
    unused: u32,
}

@group(0) @binding(0) var<uniform> fog: Fog;
// `light_fog`'s: the light each cell sends to the eye.
@group(0) @binding(1) var cells: texture_2d<f32>;
@group(0) @binding(2) var summed_out: texture_storage_2d<rgba16float, write>;
// The same, read by `behind`.
@group(0) @binding(3) var summed: texture_2d<f32>;
@group(0) @binding(4) var smooth_sampler: sampler;

// A cell and the eight around it, each of a 2 by 2 block counting the same in
// all, so the places looked at in a block's cells make one even average.
fn smoothed(corner: vec2<i32>, cell: vec2<i32>) -> vec3<f32> {
    let last = vec2<i32>(i32(fog.columns), i32(fog.lines)) - 1;
    var sum = vec3<f32>(0.0);
    for (var y = -1; y <= 1; y = y + 1) {
        for (var x = -1; x <= 1; x = x + 1) {
            let at = clamp(cell + vec2<i32>(x, y), vec2<i32>(0), last);
            let weight = f32((2 - abs(x)) * (2 - abs(y))) / 16.0;
            sum = sum + textureLoad(cells, corner + at, 0).rgb * weight;
        }
    }
    return sum;
}

@compute @workgroup_size(8, 8)
fn add_up(@builtin(global_invocation_id) id: vec3<u32>) {
    let grid = FogGrid(fog.columns, fog.lines, fog.slices, fog.across, fog.reach);
    if id.y == 0u && id.x < 2u {
        textureStore(summed_out, vec2<i32>(i32(id.x), 0), written_grid(grid, id.x));
    }
    if id.x >= grid.columns || id.y >= grid.lines {
        return;
    }
    var light = vec3<f32>(0.0);
    // What still comes through all the fog up to here.
    var through = 1.0;
    for (var slice = 0u; slice < grid.slices; slice = slice + 1u) {
        let corner = vec2<i32>(tile_corner(grid, slice));
        let deep = slice_start(grid, f32(slice) + 1.0) - slice_start(grid, f32(slice));
        let passes = exp(-fog.density * deep);
        // The share a slice hides is the share of its own light it sends.
        light = light + smoothed(corner, vec2<i32>(id.xy)) * (through * (1.0 - passes));
        through = through * passes;
        textureStore(summed_out, corner + vec2<i32>(id.xy), vec4<f32>(light, 1.0 - through));
    }
}

// Where nothing was drawn (its depth is the furthest there is), all of the fog.
@fragment
fn behind(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let uv = (in.position.xy - fog.viewport.xy) / fog.viewport.zw;
    return fog_at(summed, smooth_sampler, uv, fog.reach);
}
