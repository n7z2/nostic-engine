//! Leaves and grass (`render::leaves`) drawn for real ([`drawing`]): which light they
//! get, their backs, and how full they are far away.

mod drawing;

use bevy::{
    asset::RenderAssetUsages,
    core_pipeline::core_3d::AlphaMask3d,
    image::{ImageAddressMode, ImageSampler, ImageSamplerDescriptor},
    prelude::*,
    render::{
        mesh::{Indices, PrimitiveTopology},
        render_phase::ViewBinnedRenderPhases,
        render_resource::{Extent3d, TextureDimension, TextureFormat},
        RenderApp,
    },
};
use drawing::{color_at, Drawing, no_effects, SIZE};
use nos_engine::{
    bake::{BakeCountdown, BakePlugin},
    copies::CopiesPlugin,
    level::{LevelObject, ObjectKind},
    look::LookPlugin,
    prelude::*,
    render::{
        leaves::{InCrown, Leaves, LitAs},
        lighting::LightingMethodOverride,
    },
};

/// Sunlight from behind the view, above and to the left; no light from all around
/// but a little.
fn environment() -> NosEnvironment {
    NosEnvironment {
        ambient_color: Color::WHITE,
        ambient_intensity: 0.1,
        sun_direction: Vec3::new(1.0, -1.0, -1.0),
        sun_color: Color::WHITE,
        sun_intensity: 0.6,
        fog_enabled: false,
        color_levels: 0.0,
        dither: false,
        ..default()
    }
}

fn view_of_leaves() -> Drawing {
    let mut view = Drawing::new((environment(), no_effects()));
    BakePlugin.build(&mut view.app);
    CopiesPlugin.build(&mut view.app);
    LookPlugin.build(&mut view.app);
    view.app.world_mut().resource_mut::<BakeCountdown>().0 = None;
    view
}

fn use_method(view: &mut Drawing, method: LightingMethod) {
    view.app.insert_resource(LightingMethodOverride(Some(method)));
}

const METHODS: [LightingMethod; 2] = [LightingMethod::PerVertex, LightingMethod::PerPixel];

/// A square of `size` metres across facing the view, or away from it with its
/// triangles the other way round.
fn card(size: f32, away: bool) -> Mesh {
    let half = size / 2.0;
    let corners = [[-half, -half, 0.0], [half, -half, 0.0], [half, half, 0.0], [-half, half, 0.0]];
    let (normal, order) = if away { (-1.0, vec![0, 2, 1, 0, 3, 2]) } else { (1.0, vec![0, 1, 2, 0, 2, 3]) };
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, corners.to_vec())
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, vec![[0.0, 0.0, normal]; 4])
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, vec![[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]])
        .with_inserted_indices(Indices::U32(order))
}

fn place(view: &mut Drawing, mesh: Mesh, material: NosMaterial, at: Transform, leaves: Leaves) -> Entity {
    let world = view.app.world_mut();
    let mesh = world.resource_mut::<Assets<Mesh>>().add(mesh);
    let material = world.resource_mut::<Assets<NosMaterial>>().add(material);
    world.spawn((Mesh3d(mesh), MeshMaterial3d(material), at, Look { leaves, ..default() })).id()
}

fn cut_out() -> NosMaterial {
    NosMaterial { alpha_mode: AlphaMode::Mask(0.5), ..default() }
}

fn middle(view: &mut Drawing) -> f32 {
    color_at(&view.draw(), 0.5, 0.5).x
}

#[test]
fn the_back_of_a_face_is_drawn_when_asked_for_and_lit_from_its_side() {
    for method in METHODS {
        // What a face looking here gets, and one that's turned from the light.
        let mut seen = Vec::new();
        for (away, both_sides, light_behind) in [(false, false, false), (true, false, false), (true, true, false), (false, true, false), (false, false, true)] {
            let mut view = view_of_leaves();
            use_method(&mut view, method);
            place(&mut view, card(2.0, away), cut_out(), Transform::from_xyz(0.0, 0.0, -3.0), Leaves { both_sides, ..default() });
            if light_behind {
                view.app.world_mut().resource_mut::<NosEnvironment>().sun_direction = Vec3::new(1.0, -1.0, 1.0);
            }
            seen.push(middle(&mut view));
            if both_sides && method == LightingMethod::PerPixel {
                // Its depth is there too: no hole, and as bright.
                view.look(|picture| picture.ambient_occlusion = Some(1.0));
                assert!((middle(&mut view) - seen.last().unwrap()).abs() < 0.02);
            }
        }
        // A lamp behind it, at its front: its back is lit as a face looking this way
        // with the lamp behind it (per pixel some of the lamp's light comes back from
        // the room, whichever way a face looks).
        let mut lamp_behind = Vec::new();
        for away in [true, false] {
            let mut view = view_of_leaves();
            use_method(&mut view, method);
            view.app.world_mut().resource_mut::<NosEnvironment>().sun_intensity = 0.0;
            place(&mut view, card(2.0, away), cut_out(), Transform::from_xyz(0.0, 0.0, -3.0), Leaves { both_sides: true, ..default() });
            let light = NosPointLight { color: Color::WHITE, intensity: 6.0, range: 30.0, ..default() };
            view.app.world_mut().spawn((light, Transform::from_xyz(0.5, 0.5, -4.0)));
            lamp_behind.push(middle(&mut view));
        }
        assert!((lamp_behind[1] - lamp_behind[0]).abs() < 0.01, "{method:?}: a lamp at its front: {lamp_behind:?}");
        let [front, back, shown_back, shown_front, unlit] = seen[..] else { unreachable!() };
        assert_eq!(back, 0.0, "{method:?}: not drawn unless asked for");
        assert!(front > 3.0 * unlit && unlit > 0.0, "{method:?}: {seen:?}");
        assert!((shown_back - front).abs() < 0.02 * front, "{method:?}: the back is lit as a face turned this way: {seen:?}");
        assert!((shown_front - front).abs() < 0.01 * front, "{method:?}: the front stays: {seen:?}");
    }
}

#[test]
fn grass_is_as_bright_as_its_ground_whichever_way_it_looks() {
    for method in METHODS {
        let mut view = view_of_leaves();
        use_method(&mut view, method);
        // Seen at a slant from above: the ground, with four blades lying over it as it
        // were, each looking another way.
        let camera = view.camera;
        *view.app.world_mut().get_mut::<Transform>(camera).unwrap() = Transform::from_xyz(0.0, 3.0, 3.0).looking_at(Vec3::ZERO, Vec3::Y);
        let mut ground = Mesh::from(Plane3d::new(Vec3::Y, Vec2::splat(4.0)));
        ground.compute_normals();
        let ground_at = Transform::from_xyz(0.0, 0.0, 0.0);
        place(&mut view, ground, NosMaterial::default(), ground_at, default());
        let on_ground = color_at(&view.draw(), 0.5, 0.8).x;
        for (turn, lit_as, own) in [(0.0, LitAs::Ground, false), (2.5, LitAs::Ground, false), (2.5, LitAs::Itself, true)] {
            let leaves = Leaves { lit_as, both_sides: true, ..default() };
            let blade = place(&mut view, card(1.0, false), cut_out(), Transform::from_xyz(0.0, 0.5, 0.0), leaves);
            // Turned in the model, the object standing up: a part of it.
            let mesh = view.app.world_mut().entity_mut(blade).take::<(Mesh3d, MeshMaterial3d<NosMaterial>)>().unwrap();
            let part = view.app.world_mut().spawn((mesh, Transform::from_rotation(Quat::from_rotation_y(turn)))).id();
            view.app.world_mut().entity_mut(blade).insert(Visibility::default()).add_child(part);
            let shown = color_at(&view.draw(), 0.5, 0.45).x;
            if own {
                assert!((shown - on_ground).abs() > 0.2 * on_ground, "{method:?}: by itself it isn't: {shown}, the ground {on_ground}");
            } else {
                assert!((shown - on_ground).abs() < 0.08 * on_ground, "{method:?}, turned {turn}: {shown}, the ground {on_ground}");
            }
            view.app.world_mut().entity_mut(blade).despawn();
        }
    }
}

/// A texture of thin upright blades, a quarter of it.
fn blades(view: &mut Drawing) -> Handle<Image> {
    let pixels = (0..64 * 64).flat_map(|i| if i % 4 == 0 { [255u8; 4] } else { [0, 0, 0, 0] }).collect();
    let size = Extent3d { width: 64, height: 64, depth_or_array_layers: 1 };
    let mut image = Image::new(size, TextureDimension::D2, pixels, TextureFormat::Rgba8UnormSrgb, RenderAssetUsages::default());
    let repeat = ImageAddressMode::Repeat;
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor { address_mode_u: repeat, address_mode_v: repeat, ..ImageSamplerDescriptor::nearest() });
    view.app.world_mut().resource_mut::<Assets<Image>>().add(image)
}

#[test]
fn far_grass_stays_as_full() {
    let mut view = view_of_leaves();
    // (Without, its smaller copies soon lose it: `render::leaves`' own tests.)
    for method in METHODS {
        use_method(&mut view, method);
        let mut shares = Vec::new();
        for far in [3.0, 12.0, 24.0, 48.0] {
            let texture = blades(&mut view);
            let leaves = Leaves { full_far_away: true, ..default() };
            // It repeats, so that there's as much of it in the picture however far.
            let material = NosMaterial { texture: Some(texture), tiling: Vec2::splat(far / 6.0), unlit: true, ..cut_out() };
            let grass = place(&mut view, card(far, false), material, Transform::from_xyz(0.0, 0.0, -far), leaves);
            let image = view.draw();
            let world = view.app.world();
            let shown = world.resource::<Assets<NosMaterial>>().get(&world.get::<MeshMaterial3d<NosMaterial>>(grass).unwrap().0).unwrap();
            let picture = world.resource::<Assets<Image>>().get(shown.texture.as_ref().unwrap()).unwrap();
            assert!(shown.full_texture_of.is_some() && picture.texture_descriptor.mip_level_count == 7, "its full copy is used");
            // Well inside it.
            let inside = (40..80).flat_map(|y| (50..110).map(move |x| (x, y)));
            let light: f32 = inside.map(|(x, y)| color_at(&image, (x as f32 + 0.5) / SIZE.x as f32, (y as f32 + 0.5) / SIZE.y as f32).x).sum();
            shares.push(light / 2400.0);
            view.app.world_mut().entity_mut(grass).despawn();
        }
        assert!(shares.iter().all(|share| (share - 0.25).abs() < 0.08), "{method:?}: a quarter of it, near and far: {shares:?}");
    }
}

/// A wood as it's placed in a level: a hundred trees of one mesh, an opaque trunk and
/// a cut-out crown.
#[test]
fn copies_are_one_draw_and_only_their_leaves_are_lit_otherwise() {
    let mut view = view_of_leaves();
    let world = view.app.world_mut();
    let [trunk, crown] = [Vec3::new(0.2, 2.0, 0.2), Vec3::splat(1.0)].map(|size| world.resource_mut::<Assets<Mesh>>().add(Cuboid::from_size(size)));
    let [bark, leaf] = [NosMaterial::default(), cut_out()].map(|material| world.resource_mut::<Assets<NosMaterial>>().add(material));
    let mut scene = World::new();
    let root = scene.spawn((Transform::default(), Visibility::default())).id();
    for i in 0..100 {
        let at = Transform::from_xyz((i % 10) as f32 * 2.0 - 9.0, 0.0, -9.0 - (i / 10) as f32 * 5.0).with_rotation(Quat::from_rotation_y(i as f32));
        let tree = scene.spawn((ChildOf(root), at, Visibility::default())).id();
        for (name, mesh, material) in [("Tree.0", &trunk, &bark), ("Tree.1", &crown, &leaf)] {
            scene.spawn((ChildOf(tree), Name::new(name), Mesh3d(mesh.clone()), MeshMaterial3d(material.clone()), Transform::default(), Visibility::default()));
        }
    }
    let scene = world.resource_mut::<Assets<Scene>>().add(Scene::new(scene));
    let kind = ObjectKind::Model { path: "none.glb".into(), animated: false, autoplay: None };
    let wood = world.spawn((LevelObject(kind), SceneRoot(scene), Transform::default(), Visibility::default())).id();
    let meshes_of = |view: &mut Drawing, material: AlphaMode| -> Vec<AssetId<Mesh>> {
        let world = view.app.world_mut();
        let mut parts = world.query::<(&Mesh3d, &MeshMaterial3d<NosMaterial>)>();
        let materials = world.resource::<Assets<NosMaterial>>();
        let of_it = parts.iter(world).filter(|(_, of)| materials.get(&of.0).unwrap().alpha_mode == material).map(|(mesh, _)| mesh.0.id());
        let mut found: Vec<_> = of_it.collect();
        assert_eq!(found.len(), 100);
        found.sort();
        found.dedup();
        found
    };
    view.draw();
    assert_eq!(meshes_of(&mut view, AlphaMode::Mask(0.5)), [crown.id()]);
    let leaves = Leaves { lit_as: LitAs::Crown, both_sides: true, full_far_away: true };
    let set = CopyChoices(vec![CopySettings { mesh: "Tree".into(), leaves: Some(leaves), ..default() }]);
    view.app.world_mut().entity_mut(wood).insert(set);
    view.draw();
    let changed = meshes_of(&mut view, AlphaMode::Mask(0.5));
    assert!(changed.len() == 1 && changed[0] != crown.id(), "one mesh with other normals for all of them");
    assert_eq!(meshes_of(&mut view, AlphaMode::Opaque), [trunk.id()], "trunks keep theirs");
    let phases = view.app.sub_app(RenderApp).world().resource::<ViewBinnedRenderPhases<AlphaMask3d>>();
    let draws = |phase: &bevy::render::render_phase::BinnedRenderPhase<AlphaMask3d>| {
        phase.multidrawable_meshes.values().map(|meshes| meshes.len()).sum::<usize>() + phase.batchable_meshes.len() + phase.unbatchable_meshes.len()
    };
    assert_eq!(phases.values().map(draws).sum::<usize>(), 1, "a hundred crowns in one draw");

    // And all back as it came.
    view.app.world_mut().entity_mut(wood).remove::<CopyChoices>();
    view.draw();
    assert_eq!(meshes_of(&mut view, AlphaMode::Mask(0.5)), [crown.id()]);
}

/// One tree: a trunk, and sixty leaves linked all over its crown (`LEAST_COPIES` and
/// more of one mesh, so copies), lit as a crown set for the whole object.
#[test]
fn leaves_linked_all_over_a_tree_are_lit_as_its_one_crown() {
    for method in METHODS {
        let mut view = view_of_leaves();
        use_method(&mut view, method);
        // The sun from the right, little light from all around. No shadows: per pixel
        // the crown's right would shade its left anyway.
        let mut environment = view.app.world_mut().resource_mut::<NosEnvironment>();
        (environment.sun_direction, environment.sun_shadows) = (Vec3::new(-1.0, 0.0, 0.0), false);
        let world = view.app.world_mut();
        let [trunk, leaf] = [Vec3::new(0.2, 3.0, 0.2), Vec3::splat(0.35)].map(|size| world.resource_mut::<Assets<Mesh>>().add(Cuboid::from_size(size)));
        let [bark, green] = [NosMaterial::default(), cut_out()].map(|material| world.resource_mut::<Assets<NosMaterial>>().add(material));
        let mut scene = World::new();
        let root = scene.spawn((Transform::default(), Visibility::default())).id();
        let node = scene.spawn((ChildOf(root), Transform::from_xyz(0.0, 1.5, 0.0), Visibility::default())).id();
        scene.spawn((ChildOf(node), Name::new("Trunk.0"), Mesh3d(trunk), MeshMaterial3d(bark), Transform::default(), Visibility::default()));
        for i in 0..60 {
            // All over a ball 1.2 m across around the trunk's top.
            let (turn, up) = (i as f32 * 2.4, 1.0 - 2.0 * (i as f32 + 0.5) / 60.0);
            let out = Vec3::new(turn.cos() * (1.0 - up * up).sqrt(), up, turn.sin() * (1.0 - up * up).sqrt());
            let at = Transform::from_translation(Vec3::Y * 3.0 + out * 1.2).with_rotation(Quat::from_rotation_y(i as f32));
            let copy = scene.spawn((ChildOf(root), at, Visibility::default())).id();
            scene.spawn((ChildOf(copy), Name::new("Leaf.0"), Mesh3d(leaf.clone()), MeshMaterial3d(green.clone()), Transform::default(), Visibility::default()));
        }
        let scene = world.resource_mut::<Assets<Scene>>().add(Scene::new(scene));
        let kind = ObjectKind::Model { path: "none.glb".into(), animated: false, autoplay: None };
        let look = Look { leaves: Leaves { lit_as: LitAs::Crown, ..default() }, ..default() };
        let tree = world.spawn((LevelObject(kind), SceneRoot(scene), Transform::from_xyz(0.0, -3.0, -6.0), Visibility::default(), look)).id();
        // The crown's left and right, around its middle.
        let sides = |view: &mut Drawing| {
            let image = view.draw();
            let side = |from: u32| {
                let pixels = (52..68).flat_map(|y| (from..from + 12).map(move |x| (x, y)));
                pixels.map(|(x, y)| color_at(&image, (x as f32 + 0.5) / SIZE.x as f32, (y as f32 + 0.5) / SIZE.y as f32).x).sum::<f32>() / 192.0
            };
            (side(58), side(90))
        };
        let (left, right) = sides(&mut view);
        let world = view.app.world_mut();
        assert_eq!(world.query::<&InCrown>().iter(world).count(), 60);
        // As it'd be with each leaf its own crown: lit on its own right.
        let own = Leaves { lit_as: LitAs::Crown, ..default() };
        view.app.world_mut().entity_mut(tree).insert(CopyChoices(vec![CopySettings { mesh: "Leaf.0".into(), leaves: Some(own), ..default() }]));
        let (each_left, each_right) = sides(&mut view);
        assert!(right > 2.5 * left && each_left > 1.5 * left, "{method:?}: lit on the right only, {left} and {right}; each on its own right, {each_left} and {each_right}");
        let world = view.app.world_mut();
        assert_eq!(world.query::<&InCrown>().iter(world).count(), 0);
        world.entity_mut(tree).remove::<CopyChoices>();
        assert_eq!(sides(&mut view), (left, right), "{method:?}: as it was again");
        let phases = view.app.sub_app(RenderApp).world().resource::<ViewBinnedRenderPhases<AlphaMask3d>>();
        let draws = |phase: &bevy::render::render_phase::BinnedRenderPhase<AlphaMask3d>| {
            phase.multidrawable_meshes.values().map(|meshes| meshes.len()).sum::<usize>() + phase.batchable_meshes.len() + phase.unbatchable_meshes.len()
        };
        assert_eq!(phases.values().map(draws).sum::<usize>(), 1, "{method:?}: the leaves in one draw");
    }
}

