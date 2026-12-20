// A model element's picture (`model.rs`) over what's behind it: its colours are
// already times how solid they are, as they came out of drawing over nothing.

#import bevy_ui::ui_vertex_output::UiVertexOutput

// x: how solid the element is, with what it's in.
@group(1) @binding(0) var<uniform> opacity: vec4<f32>;
@group(1) @binding(1) var picture: texture_2d<f32>;
@group(1) @binding(2) var picture_sampler: sampler;

@fragment
fn fragment(in: UiVertexOutput) -> @location(0) vec4<f32> {
    return textureSample(picture, picture_sampler, in.uv) * opacity.x;
}
