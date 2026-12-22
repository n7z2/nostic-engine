//! Textures blended over a surface's own (`render::texture_layers`), drawn for
//! real ([`drawing`]).

mod drawing;

use bevy::{
    asset::RenderAssetUsages,
    image::ImageSampler,
    pbr::{MeshPipelineViewLayoutKey, MeshPipelineViewLayouts},
    prelude::*,
    render::{
        mesh::{Indices, PrimitiveTopology, VertexAttributeValues},
        render_resource::{AsBindGroup, BindingType, Extent3d, TextureDimension, TextureFormat, WgpuLimits},
        renderer::RenderDevice,
        RenderApp,
    },
};
use drawing::{color_at, Drawing, no_effects};
use nos_engine::{
    bake::BakeCountdown,
    look::LookPlugin,
    prelude::*,
    render::{
        lighting::LightingMethodOverride,
        texture_layers::{SurfaceLayers, PAINTED_WEIGHTS},
    },
};

const GRASS: [u8; 4] = [60, 150, 50, 255];
const DIRT: [u8; 4] = [170, 90, 40, 255];
const GRAVEL: [u8; 4] = [130, 130, 190, 255];

fn even_light() -> NosEnvironment {
    NosEnvironment {
        ambient_color: Color::WHITE,
        ambient_intensity: 0.6,
        sun_intensity: 0.0,
        fog_enabled: false,
        color_levels: 0.0,
        ..default()
    }
}

/// `pixels` from the top left, in rows of `width`.
fn texture(view: &mut Drawing, width: u32, pixels: &[[u8; 4]]) -> Handle<Image> {
    let size = Extent3d { width, height: pixels.len() as u32 / width, depth_or_array_layers: 1 };
    let format = TextureFormat::Rgba8UnormSrgb;
    let mut image = Image::new(size, TextureDimension::D2, pixels.concat(), format, RenderAssetUsages::default());
    image.sampler = ImageSampler::nearest();
    view.app.world_mut().resource_mut::<Assets<Image>>().add(image)
}

/// A wall 2 m wide and high, 2 m in front: red painted on its left quarter,
/// nothing on its right one, less and less between them. `light` is baked into
/// its vertex colours.
fn wall(painted: bool, light: Option<f32>) -> Mesh {
    let (mut positions, mut uvs, mut weights) = (vec![], vec![], vec![]);
    for (x, red) in [(-1.0f32, 255), (-0.5, 255), (0.5, 0), (1.0, 0)] {
        for y in [-1.0f32, 1.0] {
            positions.push([x, y, -2.0]);
            uvs.push([(x + 1.0) / 2.0, (1.0 - y) / 2.0]);
            weights.push([red, 0u8, 0, 255]);
        }
    }
    let indices = (0..3).flat_map(|i| [0, 2, 1, 1, 2, 3].map(|v| v + i * 2)).collect();
    let mut mesh = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, vec![[0.0f32, 0.0, 1.0]; positions.len()]);
    if let Some(light) = light {
        mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, vec![[light, light, light, 1.0]; positions.len()]);
    }
    if painted {
        mesh.insert_attribute(PAINTED_WEIGHTS, VertexAttributeValues::Unorm8x4(weights));
    }
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
    mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, uvs);
    mesh.insert_indices(Indices::U32(indices));
    mesh
}

/// The colours of `mesh` in `material` at its left, in its middle and at its
/// right.
fn seen(view: &mut Drawing, mesh: Mesh, material: NosMaterial) -> [Vec3; 3] {
    let world = view.app.world_mut();
    let mesh = world.resource_mut::<Assets<Mesh>>().add(mesh);
    let material = world.resource_mut::<Assets<NosMaterial>>().add(material);
    let wall = world.spawn((Mesh3d(mesh), MeshMaterial3d(material))).id();
    let image = view.draw();
    view.app.world_mut().despawn(wall);
    [0.25, 0.5, 0.75].map(|x| color_at(&image, x, 0.5))
}

fn close(a: Vec3, b: Vec3) -> bool {
    (a - b).abs().max_element() < 0.012
}

/// How many textures a surface's shader is given lit per pixel, in a view with
/// ambient occlusion: the view's and the material's. Counted here, as wgpu only
/// looks at each alone, and a card that can't have them all would refuse to draw.
#[cfg(debug_assertions)]
fn textures_read(view: &Drawing) -> usize {
    let world = view.app.sub_app(RenderApp).world();
    let key = MeshPipelineViewLayoutKey::DEPTH_PREPASS | MeshPipelineViewLayoutKey::NORMAL_PREPASS;
    let of_view = world.resource::<MeshPipelineViewLayouts>()[key.bits() as usize].texture_count;
    let own = NosMaterial::bind_group_layout_entries(world.resource::<RenderDevice>(), true);
    of_view + own.iter().filter(|entry| matches!(entry.ty, BindingType::Texture { .. })).count()
}

fn use_method(view: &mut Drawing, method: LightingMethod) {
    view.app.insert_resource(LightingMethodOverride(Some(method)));
}

#[test]
fn layers_show_where_they_are_painted_in_both_lighting_methods() {
    // As a weak graphics card, but Bevy's culling needs more storage buffers.
    let limits = WgpuLimits { max_storage_buffers_per_shader_stage: u32::MAX, ..default() };
    let most = limits.max_sampled_textures_per_shader_stage as usize;
    let mut view = Drawing::with_limits((even_light(), no_effects()), limits);
    // Every one of them, the last the level's lightmaps (`NosMaterial::lightmaps`).
    #[cfg(debug_assertions)] // Bevy counts its own only then
    assert!((most, textures_read(&view)) == (16, 16), "{} textures read, of {most}", textures_read(&view));
    let [grass, dirt, gravel] = [GRASS, DIRT, GRAVEL].map(|color| texture(&mut view, 1, &[color]));
    // Bumps and a shiny map for the grass, as a model's own.
    let bumps = texture(&mut view, 1, &[[188, 188, 255, 255]]);
    let shine = texture(&mut view, 1, &[[0, 128, 0, 255]]);
    let of = |texture: &Handle<Image>| NosMaterial { texture: Some(texture.clone()), ..default() };
    let with = |layers: SurfaceLayers| NosMaterial { layers: Some(layers), ..of(&grass) };
    let red = |texture: &Handle<Image>| SurfaceLayers { textures: [Some(texture.clone()), None, None], ..default() };
    for method in [LightingMethod::PerVertex, LightingMethod::PerPixel] {
        use_method(&mut view, method);
        for light in [None, Some(0.5)] {
            let plain = seen(&mut view, wall(false, light), of(&grass));
            let all_dirt = seen(&mut view, wall(false, light), of(&dirt));
            assert!(plain[0].y > plain[0].x * 2.0 && all_dirt[0].x > all_dirt[0].y * 2.0, "lit: {plain:?}, {all_dirt:?}");
            let layered = seen(&mut view, wall(true, light), with(red(&dirt)));
            let half = (plain[1] + all_dirt[1]) / 2.0;
            let wanted = [all_dirt[0], half, plain[2]];
            assert!(layered.iter().zip(wanted).all(|(a, b)| close(*a, b)), "{method:?}, {light:?}: {layered:?}, not {wanted:?}");
            // Nothing painted, or painted for a layer with no texture: its own.
            let bare = seen(&mut view, wall(false, light), with(red(&dirt)));
            let not_there = SurfaceLayers { textures: [None, Some(dirt.clone()), None], ..default() };
            let other = seen(&mut view, wall(true, light), with(not_there));
            assert!((0..3).all(|i| close(bare[i], plain[i]) && close(other[i], plain[i])), "{method:?}: {bare:?}, {other:?}");
        }
        // The colour over all of it, as on a surface of one texture.
        let tint = Color::linear_rgb(0.5, 1.0, 0.25);
        let tinted = seen(&mut view, wall(true, None), NosMaterial { base_color: tint, ..with(red(&dirt)) });
        let wanted = seen(&mut view, wall(false, None), NosMaterial { base_color: tint, ..of(&dirt) });
        assert!(close(tinted[0], wanted[0]), "{method:?}: {tinted:?}, {wanted:?}");
        // A mask instead, whatever is painted on the mesh: green on its left half,
        // half green and half blue on its right one; stretched smoothly between.
        let mask = texture(&mut view, 4, &[[0, 255, 0, 255], [0, 255, 0, 255], [0, 128, 128, 255], [0, 128, 128, 255]]);
        let layers = SurfaceLayers { textures: [None, Some(dirt.clone()), Some(gravel.clone())], mask: Some(mask), ..default() };
        let masked = seen(&mut view, wall(true, None), with(layers));
        let [all_dirt, all_gravel] = [&dirt, &gravel].map(|t| seen(&mut view, wall(false, None), of(t)));
        assert!(close(masked[0], all_dirt[0]), "{method:?}: {masked:?}, {all_dirt:?}");
        assert!(close(masked[2], (all_dirt[2] + all_gravel[2]) / 2.0), "{method:?}: {masked:?}, {all_gravel:?}");
    }

    // With every effect, shadows and all of a surface's maps: the most textures a
    // shader reads. Its own bumps and shine don't show through the dirt.
    view.look(|p| *p = PictureSettings { volumetric_fog: Some(0.02), fog_distance: Some(20.0), ..default() });
    view.app.world_mut().spawn((NosPointLight { shadows: true, range: 12.0, ..default() }, Transform::from_xyz(-1.0, 1.0, 0.0)));
    let mapped = |layers| NosMaterial {
        normal_map: Some(bumps.clone()),
        metallic_roughness_map: Some(shine.clone()),
        layers,
        ..of(&grass)
    };
    let bumpy = |painted| wall(painted, None).with_generated_tangents().unwrap();
    let own = seen(&mut view, bumpy(false), mapped(None));
    let flat = seen(&mut view, bumpy(false), of(&dirt));
    let mask = texture(&mut view, 2, &[[255, 0, 0, 255], [0, 0, 0, 255]]);
    for layers in [red(&dirt), SurfaceLayers { mask: Some(mask), ..red(&dirt) }] {
        let layered = seen(&mut view, bumpy(true), mapped(Some(layers)));
        assert!(close(layered[0], flat[0]) && close(layered[2], own[2]), "{layered:?}, dirt {flat:?}, grass {own:?}");
    }
    let flat_grass = seen(&mut view, bumpy(false), of(&grass));
    assert!(!close(own[0], flat_grass[0]), "its bumps do show by themselves: {own:?}, {flat_grass:?}");
}

/// Each layer repeats as often as it says, and its pixels stay sharp squares.
#[test]
fn each_layer_repeats_as_often_as_it_says() {
    let mut view = Drawing::new((even_light(), no_effects()));
    use_method(&mut view, LightingMethod::PerVertex);
    let grass = texture(&mut view, 1, &[GRASS]);
    let stripes = texture(&mut view, 2, &[[255, 0, 0, 255], [0, 0, 255, 255]]);
    let mut at = |tiling: Vec2| {
        let layers = SurfaceLayers { textures: [None, Some(stripes.clone()), None], tiling: [Vec2::ONE, tiling, Vec2::ONE], mask: None };
        let mut mesh = wall(true, Some(1.0));
        mesh.insert_attribute(PAINTED_WEIGHTS, VertexAttributeValues::Unorm8x4(vec![[0, 255, 0, 255]; 8]));
        let material = NosMaterial { texture: Some(grass.clone()), layers: Some(layers), ..default() };
        seen(&mut view, mesh, material).map(|c| if c.x > 0.9 && c.z < 0.01 { 'r' } else if c.z > 0.9 && c.x < 0.01 { 'b' } else { '?' })
    };
    // 0.25, 0.5 and 0.75 over the picture are 0.12, 0.5 and 0.88 over the wall.
    assert_eq!([at(Vec2::ONE)[0], at(Vec2::ONE)[2]], ['r', 'b']);
    assert_eq!([at(Vec2::new(4.0, 1.0))[0], at(Vec2::new(4.0, 1.0))[2]], ['r', 'b']);
    assert_eq!([at(Vec2::new(5.0, 1.0))[0], at(Vec2::new(5.0, 1.0))[2]], ['b', 'r']);
}

/// A look's layers are drawn in the frame it changes, and in the first frame of a
/// model's part: none is drawn with its own texture alone.
#[test]
fn layers_are_drawn_in_the_frame_a_look_changes() {
    let mut view = Drawing::new((even_light(), no_effects()));
    view.app.init_resource::<BakeCountdown>();
    LookPlugin.build(&mut view.app); // it only adds systems
    use_method(&mut view, LightingMethod::PerVertex);
    let grass = texture(&mut view, 1, &[GRASS]);
    // As if loaded from a file.
    let dirt = view.app.world().resource::<AssetServer>().load::<Image>("dirt.png");
    let pixels = texture(&mut view, 1, &[DIRT]);
    let mut images = view.app.world_mut().resource_mut::<Assets<Image>>();
    let pixels = images.get(&pixels).unwrap().clone();
    images.insert(&dirt, pixels);
    let mut mesh = wall(false, None);
    mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, vec![[1.0f32, 0.0, 0.0, 1.0]; 8]);
    view.draw();
    let red = TextureLayer { texture: Some("dirt.png".into()), tiling: [1.0; 2] };
    let look = Look { layers: TextureLayers { red, ..default() }, ..default() };
    let world = view.app.world_mut();
    let mesh = world.resource_mut::<Assets<Mesh>>().add(mesh);
    let material = world.resource_mut::<Assets<StandardMaterial>>().add(StandardMaterial { base_color_texture: Some(grass), ..default() });
    let root = world.spawn((look, Transform::default(), Visibility::default())).id();
    world.spawn((Mesh3d(mesh), MeshMaterial3d(material), ChildOf(root)));
    for frame in 0..4 {
        let color = color_at(&view.next_frame(), 0.5, 0.5);
        assert!(color.x > color.y * 2.0, "frame {frame} isn't all dirt: {color:?}");
        view.app.world_mut().get_mut::<Look>(root).unwrap().layers.red.tiling[0] += 1.0;
    }
}
