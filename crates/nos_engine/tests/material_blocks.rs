//! Materials built from blocks (`material::graph`) drawn for real ([`drawing`]), in both
//! lighting methods: their colour lit as a plain material's, their glow whatever the
//! light, their cut-out, a value changed without another shader, and their three
//! textures each read.

mod drawing;

use bevy::{
    asset::RenderAssetUsages,
    image::ImageSampler,
    prelude::*,
    render::render_resource::{Extent3d, TextureDimension, TextureFormat},
};
use drawing::{color_at, no_effects, Drawing};
use nos_engine::{
    material::{
        graph::{BlockKind, MaterialGraph},
        Blend, MaterialAsset,
    },
    prelude::*,
    render::lighting::LightingMethodOverride,
};

/// The sun from behind the view, some light from all around; no fog or colour levels.
fn lit() -> NosEnvironment {
    NosEnvironment {
        ambient_color: Color::WHITE,
        ambient_intensity: 0.3,
        sun_direction: Vec3::new(0.3, -0.5, -1.0),
        sun_color: Color::WHITE,
        sun_intensity: 0.6,
        fog_enabled: false,
        color_levels: 0.0,
        ..default()
    }
}

/// Blocks with one block of `kind` into the Output's input `input`.
fn into_output(kind: BlockKind, input: usize) -> MaterialGraph {
    let mut graph = MaterialGraph::from_settings([1.0; 4], None, [1.0; 2], [0.0; 2], false);
    graph.lines.clear();
    let block = graph.add(kind, [0.0; 2]);
    graph.join(block, 0, 0, input);
    graph
}

/// The middle of the picture, with `material` on a wall in front.
fn seen(view: &mut Drawing, material: NosMaterial) -> Vec3 {
    let wall = view.solid(Vec3::new(20.0, 20.0, 0.1), Vec3::new(0.0, 0.0, -3.0), material);
    let colour = color_at(&view.draw(), 0.5, 0.5);
    view.app.world_mut().despawn(wall);
    colour
}

/// A texture of one pixel of `colour`.
fn texture(view: &mut Drawing, colour: [u8; 4]) -> Handle<Image> {
    let size = Extent3d { width: 1, height: 1, depth_or_array_layers: 1 };
    let mut image = Image::new(size, TextureDimension::D2, colour.to_vec(), TextureFormat::Rgba8UnormSrgb, RenderAssetUsages::default());
    image.sampler = ImageSampler::nearest();
    view.app.world_mut().resource_mut::<Assets<Image>>().add(image)
}

fn close(a: Vec3, b: Vec3) -> bool {
    (a - b).abs().max_element() < 0.01
}

#[test]
fn blocks_draw_as_a_plain_material_in_both_lighting_methods() {
    let mut view = Drawing::new((lit(), no_effects()));
    let orange = [0.8, 0.4, 0.2, 1.0];
    for method in [LightingMethod::PerVertex, LightingMethod::PerPixel] {
        view.app.insert_resource(LightingMethodOverride(Some(method)));
        // A colour, lit.
        let plain = seen(&mut view, MaterialAsset { colour: orange, ..default() }.surface(None));
        let blocks = MaterialAsset { graph: Some(into_output(BlockKind::Colour { value: orange }, 0)), ..default() }.surface(None);
        assert!(blocks.graph.is_some());
        let drawn = seen(&mut view, blocks.clone());
        assert!(plain.x > 0.05 && close(plain, drawn), "{method:?}: plain {plain}, from blocks {drawn}");
        // Another value: another colour, the same shader.
        let mut blue = blocks.clone();
        let linear = Color::srgb(0.2, 0.4, 0.8).to_linear();
        blue.graph_values.values[0] = Vec4::new(linear.red, linear.green, linear.blue, 1.0);
        let other = seen(&mut view, blue);
        let wanted = seen(&mut view, MaterialAsset { colour: [0.2, 0.4, 0.8, 1.0], ..default() }.surface(None));
        assert!(close(other, wanted) && other.z > other.x, "{method:?}: {other}, plain {wanted}");
        // A glow, added whatever the light: as bright as a plain glowing one in the dark.
        let glow = [0.6, 0.2, 0.3, 1.0];
        let dark = NosEnvironment { ambient_intensity: 0.0, sun_intensity: 0.0, ..lit() };
        *view.app.world_mut().resource_mut::<NosEnvironment>() = dark;
        let plain = seen(&mut view, MaterialAsset { colour: glow, glow: true, ..default() }.surface(None));
        let drawn = seen(&mut view, MaterialAsset { graph: Some(into_output(BlockKind::Colour { value: glow }, 1)), ..default() }.surface(None));
        assert!(plain.x > 0.05 && close(plain, drawn), "{method:?}: glowing {plain}, from blocks {drawn}");
        // Three textures multiplied into its glow: each read, where it's bound.
        let mut graph = into_output(BlockKind::Colour { value: [1.0; 4] }, 1);
        let mut last = graph.blocks.iter().find(|block| matches!(block.kind, BlockKind::Colour { .. })).unwrap().id;
        for nth in 0..3 {
            let read = graph.add(BlockKind::Texture { file: Some(format!("{nth}.png")) }, [0.0; 2]);
            let times = graph.add(BlockKind::Multiply, [0.0; 2]);
            (graph.join(last, 0, times, 0), graph.join(read, 0, times, 1), graph.join(times, 0, 0, 1));
            last = times;
        }
        let material = MaterialAsset { graph: Some(graph), ..default() };
        assert_eq!(material.textures().len(), 3);
        // Red and green kept by the first two, green and blue by the last: green alone.
        let [first, second, third] = [[255, 255, 0, 255], [255, 255, 255, 255], [0, 255, 255, 255]].map(|colour| texture(&mut view, colour));
        let drawn = seen(&mut view, material.surface_with(&[Some(first.clone()), Some(second.clone()), Some(third.clone())]));
        assert!(drawn.y > 0.5 && drawn.x < 0.05 && drawn.z < 0.05, "{method:?}: three textures, green alone: {drawn}");
        let black = texture(&mut view, [0, 0, 0, 255]);
        let drawn = seen(&mut view, material.surface_with(&[Some(first), Some(black), Some(third)]));
        assert!(drawn.max_element() < 0.05, "{method:?}: the second black: {drawn}");
        *view.app.world_mut().resource_mut::<NosEnvironment>() = lit();
        // Cut out where its Cut-out is under a half.
        for (cut, shown) in [(0.2, false), (0.8, true)] {
            let mut graph = into_output(BlockKind::Colour { value: orange }, 0);
            let number = graph.add(BlockKind::Number { value: cut }, [0.0; 2]);
            graph.join(number, 0, 0, 3);
            let drawn = seen(&mut view, MaterialAsset { graph: Some(graph), blend: Blend::CutOut, ..default() }.surface(None));
            assert_eq!(drawn.x > 0.05, shown, "{method:?}: cut-out {cut}: {drawn}");
        }
    }
}

/// A cut-out of blocks with ambient occlusion on (the default): what's behind shows
/// through its holes, as its depth is left out where they are too (the cut-out depth
/// shader with their function in it), and where it's solid it hides what's behind.
#[test]
fn a_cut_out_of_blocks_shows_what_is_behind_with_ambient_occlusion() {
    let mut view = Drawing::new((lit(), no_effects()));
    view.look(|picture| picture.ambient_occlusion = Some(1.0));
    let green = [0.2, 0.8, 0.2, 1.0];
    view.solid(Vec3::new(20.0, 20.0, 0.1), Vec3::new(0.0, 0.0, -6.0), MaterialAsset { colour: green, ..default() }.surface(None));
    for method in [LightingMethod::PerVertex, LightingMethod::PerPixel] {
        view.app.insert_resource(LightingMethodOverride(Some(method)));
        for (cut, shown) in [(0.2, false), (0.8, true)] {
            let mut graph = into_output(BlockKind::Colour { value: [0.8, 0.2, 0.2, 1.0] }, 0);
            let number = graph.add(BlockKind::Number { value: cut }, [0.0; 2]);
            graph.join(number, 0, 0, 3);
            let drawn = seen(&mut view, MaterialAsset { graph: Some(graph), blend: Blend::CutOut, ..default() }.surface(None));
            let behind = drawn.y > drawn.x && drawn.y > 0.05;
            assert_eq!(behind, !shown, "{method:?}, cut-out {cut}: {drawn} (the green wall behind where it's cut out)");
            assert!(shown || drawn.y > 0.05, "{method:?}: through its holes, not the empty picture: {drawn}");
        }
    }
}
