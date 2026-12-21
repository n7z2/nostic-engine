//! What sways in the wind (`render::wind`), drawn for real ([`drawing`]): the
//! picture, shadows and the depth ambient occlusion looks at move together.

mod drawing;

use bevy::{
    asset::RenderAssetUsages,
    core_pipeline::core_3d::Opaque3d,
    prelude::*,
    render::{
        mesh::{Indices, PrimitiveTopology},
        render_phase::ViewBinnedRenderPhases,
        RenderApp,
    },
};
use drawing::{Drawing, no_effects, SIZE};
use nos_engine::{
    bake::{BakeCountdown, BakePlugin},
    copies::CopiesPlugin,
    level::{LevelObject, ObjectKind},
    look::LookPlugin,
    prelude::*,
    render::{lighting::LightingMethodOverride, wind::WindMotion},
};

/// A wind to the right. The sun shines along the view and to the left.
fn environment() -> NosEnvironment {
    NosEnvironment {
        ambient_color: Color::WHITE,
        ambient_intensity: 0.2,
        sun_direction: Vec3::new(-0.4, 0.0, -1.0),
        sun_color: Color::WHITE,
        sun_intensity: 0.5,
        fog_enabled: false,
        color_levels: 0.0,
        wind: Wind { strength: 3.0, direction: 90.0 },
        ..default()
    }
}

/// A view of things that sway. The wind stands still but for [`blow_for`].
fn windy_view() -> Drawing {
    let mut view = Drawing::new((environment(), no_effects()));
    BakePlugin.build(&mut view.app);
    CopiesPlugin.build(&mut view.app);
    LookPlugin.build(&mut view.app);
    view.app.world_mut().resource_mut::<BakeCountdown>().0 = None;
    view.app.world_mut().resource_mut::<WindMotion>().step = Some(0.0);
    view
}

/// Has the wind go on for some seconds.
fn blow_for(view: &mut Drawing, seconds: f64) {
    view.app.world_mut().resource_mut::<WindMotion>().step = Some(seconds);
    view.app.update();
    view.app.world_mut().resource_mut::<WindMotion>().step = Some(0.0);
}

fn set_wind(view: &mut Drawing, strength: f32) {
    view.app.world_mut().resource_mut::<NosEnvironment>().wind.strength = strength;
}

fn sways(distance: f32, painted: bool) -> Look {
    Look { sway: Sway { distance, speed: 0.5, painted }, ..default() }
}

const RED: Color = Color::linear_rgb(0.9, 0.0, 0.0);

/// A red post 3 m high and 6 m in front, held at its middle.
fn post(view: &mut Drawing, right: f32, alpha_mode: AlphaMode) -> Entity {
    let material = NosMaterial { base_color: RED, alpha_mode, ..default() };
    let post = view.solid(Vec3::new(0.3, 3.0, 0.3), Vec3::new(right, 0.0, -6.0), material);
    view.app.world_mut().entity_mut(post).insert(sways(0.5, false));
    post
}

fn wall(view: &mut Drawing) {
    view.solid(Vec3::new(40.0, 40.0, 0.2), Vec3::new(0.0, 0.0, -8.1), NosMaterial::default());
}

fn pixels(image: &Image) -> Vec<LinearRgba> {
    let places = (0..SIZE.y).flat_map(|y| (0..SIZE.x).map(move |x| (x, y)));
    places.map(|(x, y)| image.get_color_at(x, y).unwrap().to_linear()).collect()
}

fn is_red(color: &LinearRgba) -> bool {
    color.red > 0.02 && color.green < 0.3 * color.red
}

/// Where something red is drawn.
fn red(image: &Image) -> Vec<bool> {
    pixels(image).iter().map(is_red).collect()
}

/// The middle, from the left, of what there is in a row of the picture.
fn middle(there: &[bool], row: u32) -> f32 {
    let row = &there[(row * SIZE.x) as usize..][..SIZE.x as usize];
    let found: Vec<usize> = row.iter().enumerate().filter(|(_, there)| **there).map(|(x, _)| x).collect();
    assert!(!found.is_empty(), "nothing in the row");
    found.iter().sum::<usize>() as f32 / found.len() as f32
}

/// Darker than half the brightest of its row, and not red: near the middle, as a
/// lamp's light fades to the sides.
fn shadow(image: &Image) -> Vec<bool> {
    let all = pixels(image);
    let rows = all.chunks(SIZE.x as usize);
    rows.flat_map(|row| {
        let brightest = row.iter().map(|color| color.green).fold(0.0, f32::max);
        let is_dark = move |(x, color): (usize, &LinearRgba)| (45..115).contains(&x) && !is_red(color) && color.green < 0.5 * brightest;
        row.iter().enumerate().map(is_dark).collect::<Vec<_>>()
    })
    .collect()
}

#[test]
fn what_sways_its_shadow_and_its_depth_move_together() {
    for (what, lamp, alpha_mode) in [
        ("the sun", None, AlphaMode::Opaque),
        ("the sun, cut out", None, AlphaMode::Mask(0.5)),
        ("a lamp", Some(None), AlphaMode::Opaque),
        ("a lamp, cut out", Some(None), AlphaMode::Mask(0.5)),
        ("a spot light", Some(Some(80.0)), AlphaMode::Opaque),
        ("a spot light, cut out", Some(Some(80.0)), AlphaMode::Mask(0.5)),
    ] {
        let mut view = windy_view();
        wall(&mut view);
        post(&mut view, 0.0, alpha_mode);
        if let Some(angle) = lamp {
            view.app.world_mut().resource_mut::<NosEnvironment>().sun_intensity = 0.0;
            let light = NosPointLight { color: Color::WHITE, intensity: 6.0, range: 30.0, angle, ..default() };
            view.app.world_mut().spawn((light, Transform::from_xyz(2.0, 0.0, 0.0)));
        }
        // A metre up the post, and up its shadow.
        let (post_row, shadow_row) = (42, if lamp.is_some() { 43 } else { 47 });
        let moved_by = |image: &Image, still: &Image| {
            let post = middle(&red(image), post_row) - middle(&red(still), post_row);
            (post, middle(&shadow(image), shadow_row) - middle(&shadow(still), shadow_row))
        };
        set_wind(&mut view, 0.0);
        let still = view.draw();
        set_wind(&mut view, 3.0);
        let mut seen = Vec::new();
        for _ in 0..3 {
            blow_for(&mut view, 1.3);
            let image = view.draw();
            let (post, shadow) = moved_by(&image, &still);
            // Pixels for each metre, the post's front 5.85 m away and the wall 8;
            // a lamp 6 m before the post throws its shadow a third further.
            let shadow_for_post = if lamp.is_some() { 5.85 / 8.0 * 8.0 / 6.0 } else { 5.85 / 8.0 };
            assert!(post > 4.0, "{what}: the post goes with the wind, {post}");
            assert!((shadow - post * shadow_for_post).abs() < 2.0, "{what}: the shadow moved by {shadow}, the post by {post}");

            // With ambient occlusion its depth is drawn before. Where that says
            // something else, the wall or the post has holes.
            view.look(|picture| picture.ambient_occlusion = Some(1.0));
            let with_depth = view.draw();
            view.look(|picture| picture.ambient_occlusion = Some(0.0));
            assert!(pixels(&with_depth).iter().all(|color| color.red > 0.01), "{what}: a hole down to the background");
            assert!(red(&with_depth) == red(&image), "{what}: the post is elsewhere with ambient occlusion");
            seen.push(post);
        }
        assert!((seen[0] - seen[1]).abs() > 0.4 || (seen[1] - seen[2]).abs() > 0.4, "{what}: it moves on, {seen:?}");
        // At rest to the pixel, whatever the time.
        view.app.insert_resource(ShowFlags { wind: false, ..default() });
        assert!(pixels(&view.draw()) == pixels(&still), "{what}: at rest with Show > Wind off");
    }
}

#[test]
fn it_sways_the_same_lit_per_vertex_and_stops_with_the_view_modes_drawn_at_rest() {
    let mut view = windy_view();
    wall(&mut view);
    let post = post(&mut view, 0.0, AlphaMode::Opaque);
    blow_for(&mut view, 2.0);
    let per_pixel = red(&view.draw());
    view.app.insert_resource(LightingMethodOverride(Some(LightingMethod::PerVertex)));
    let per_vertex = red(&view.draw());
    assert!(per_vertex == per_pixel);
    *view.app.world_mut().resource_mut::<DrawMode>() = DrawMode::LitWireframe;
    let at_rest = red(&view.draw());
    assert!(at_rest != per_vertex, "its edges are drawn at rest, so it is too");
    *view.app.world_mut().resource_mut::<DrawMode>() = DrawMode::Lit;
    view.app.world_mut().entity_mut(post).remove::<Look>();
    assert!((middle(&red(&view.draw()), 42) - middle(&at_rest, 42)).abs() < 1.0, "without Sway it stays still");
}

#[test]
fn it_is_drawn_when_only_the_wind_brings_it_into_view() {
    let mut view = windy_view();
    // Just left of the view at rest.
    let post = post(&mut view, -5.1, AlphaMode::Opaque);
    set_wind(&mut view, 0.0);
    assert!(!red(&view.draw()).contains(&true), "out of view");
    set_wind(&mut view, 10.0);
    blow_for(&mut view, 1.0);
    assert!(red(&view.draw()).contains(&true), "blown into it");
    // And not when it doesn't sway any more.
    view.app.world_mut().entity_mut(post).remove::<Look>();
    assert!(!red(&view.draw()).contains(&true));
}

#[test]
fn painted_it_moves_where_its_white() {
    let mut view = windy_view();
    // A cloth 1 m wide hanging from y = 1 to -1: black above, white below.
    let corners = [[-0.5, -1.0, 0.0], [0.5, -1.0, 0.0], [0.5, 1.0, 0.0], [-0.5, 1.0, 0.0]];
    let mesh = |above: Option<[f32; 4]>| {
        let mesh = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
            .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, corners.to_vec())
            .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, vec![[0.0, 0.0, 1.0]; 4])
            .with_inserted_indices(Indices::U32(vec![0, 1, 2, 0, 2, 3]));
        let Some(above) = above else { return mesh };
        mesh.with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, vec![[1.0; 4], [1.0; 4], above, above])
    };
    let world = view.app.world_mut();
    let material = world.resource_mut::<Assets<NosMaterial>>().add(NosMaterial { base_color: RED, ..default() });
    let [painted, white, plain] =
        [Some([0.0, 0.0, 0.0, 1.0]), Some([1.0; 4]), None].map(|above| world.resource_mut::<Assets<Mesh>>().add(mesh(above)));
    let cloth = world.spawn((Mesh3d(painted.clone()), MeshMaterial3d(material), Transform::from_xyz(0.0, 0.0, -4.0), sways(0.3, true))).id();
    let (top, bottom) = (60 - 24, 60 + 24);
    let shown = red(&view.draw());
    let [above, below] = [top, bottom].map(|row| middle(&shown, row) - (SIZE.x as f32 - 1.0) / 2.0);
    assert!(above.abs() < 2.0 && below > 4.0, "held above ({above}), moving below ({below})");
    assert!(view.app.world().get::<SwayProblem>(cloth).is_none());

    // With a texture layer where the same red is painted: both, the white half red.
    let world = view.app.world_mut();
    let paint = world.resource::<AssetServer>().load::<Image>("paint.png");
    let pixel = bevy::render::render_resource::Extent3d::default();
    let format = bevy::render::render_resource::TextureFormat::Rgba8UnormSrgb;
    let only_red = Image::new_fill(pixel, bevy::render::render_resource::TextureDimension::D2, &[230, 0, 0, 255], format, default());
    world.resource_mut::<Assets<Image>>().insert(&paint, only_red);
    let plain_white = world.resource_mut::<Assets<NosMaterial>>().add(NosMaterial::default());
    let red_layer = TextureLayer { texture: Some("paint.png".into()), ..default() };
    let look = Look { layers: TextureLayers { red: red_layer, ..default() }, ..sways(0.3, true) };
    let layered = world.spawn((Mesh3d(painted.clone()), MeshMaterial3d(plain_white), Transform::from_xyz(0.0, 0.0, -4.0), look)).id();
    world.entity_mut(cloth).insert(Visibility::Hidden);
    let image = view.draw();
    let there: Vec<bool> = pixels(&image).iter().map(|color| color.red > 0.02).collect();
    let moved = [top, bottom].map(|row| middle(&there, row) - (SIZE.x as f32 - 1.0) / 2.0);
    assert!(moved[0].abs() < 2.0 && (moved[1] - below).abs() < 1.5, "with a layer too: {moved:?}, without {below}");
    assert!((middle(&red(&image), bottom) - middle(&there, bottom)).abs() < 1.0, "the layer where it's painted");
    assert!(!red(&image)[(top * SIZE.x) as usize..][..SIZE.x as usize].contains(&true), "and not where it isn't");
    view.app.world_mut().entity_mut(layered).despawn();
    view.app.world_mut().entity_mut(cloth).insert(Visibility::Visible);

    // White all over: all of it goes, as its white half did.
    view.app.world_mut().entity_mut(cloth).remove::<Look>();
    view.draw();
    view.app.world_mut().entity_mut(cloth).insert((Mesh3d(white), sways(0.3, true)));
    let shown = red(&view.draw());
    let moved = [top, bottom].map(|row| middle(&shown, row) - (SIZE.x as f32 - 1.0) / 2.0);
    assert!(moved.iter().all(|by| (by - below).abs() < 1.5), "{moved:?}, its white half moved {below}");
    assert!(view.app.world().get::<SwayProblem>(cloth).is_none());

    // Nothing painted: it stays still, and says so.
    view.app.world_mut().entity_mut(cloth).remove::<Look>();
    view.draw();
    view.app.world_mut().entity_mut(cloth).insert((Mesh3d(plain), sways(0.3, true)));
    let shown = red(&view.draw());
    assert!((middle(&shown, bottom) - (SIZE.x as f32 - 1.0) / 2.0).abs() < 1.0);
    assert!(view.app.world().get::<SwayProblem>(cloth).and_then(|problem| problem.of(None)).is_some_and(|text| text.contains("Blender")));
}

/// Ten posts side by side, ten rows of them behind each other: copies of a mesh in
/// a model as it's placed in a level.
fn field_of_posts(view: &mut Drawing) -> Entity {
    let world = view.app.world_mut();
    let mesh = world.resource_mut::<Assets<Mesh>>().add(Cuboid::new(0.2, 3.0, 0.2));
    let material = world.resource_mut::<Assets<NosMaterial>>().add(NosMaterial { base_color: RED, ..default() });
    let mut scene = World::new();
    let root = scene.spawn((Transform::default(), Visibility::default())).id();
    for i in 0..100 {
        let at = Vec3::new((i % 10) as f32 - 4.5, 0.0, -9.0 - (i / 10) as f32 * 20.0);
        let part = (Name::new("Post"), Mesh3d(mesh.clone()), MeshMaterial3d(material.clone()), Transform::default(), Visibility::default());
        scene.spawn((ChildOf(root), Transform::from_translation(at), Visibility::default())).with_child(part);
    }
    let scene = world.resource_mut::<Assets<Scene>>().add(Scene::new(scene));
    let kind = ObjectKind::Model { path: "none.glb".into(), animated: false, autoplay: None };
    world.spawn((LevelObject(kind), SceneRoot(scene), Transform::default(), Visibility::default())).id()
}

#[test]
fn copies_sway_each_in_its_own_way_in_one_draw() {
    let mut view = windy_view();
    let object = field_of_posts(&mut view);
    let sway = Some(Sway { distance: 0.15, speed: 0.5, painted: false });
    view.app.world_mut().entity_mut(object).insert(CopyChoices(vec![CopySettings { mesh: "Post".into(), sway, ..default() }]));
    // The nearest row's posts, each near where it is at rest; 1.2 m up.
    let row = 46;
    let places = |image: &Image| -> Vec<f32> {
        let there = red(image);
        (0..10)
            .map(|i| {
                let at = (SIZE.x as f32 / 2.0 + (i as f32 - 4.5) * 103.9 / 8.9) as usize;
                let near: Vec<usize> = (at - 3..at + 9).filter(|x| there[row * SIZE.x as usize + x]).collect();
                near.iter().sum::<usize>() as f32 / near.len() as f32
            })
            .collect()
    };
    set_wind(&mut view, 0.0);
    let still = places(&view.draw());
    set_wind(&mut view, 3.0);
    blow_for(&mut view, 1.0);
    let moved: Vec<f32> = places(&view.draw()).iter().zip(&still).map(|(now, was)| now - was).collect();
    let (least, most) = moved.iter().fold((f32::MAX, f32::MIN), |(least, most), by| (least.min(*by), most.max(*by)));
    assert!(least >= 0.0 && most > 1.5, "all go with the wind: {moved:?}");
    assert!(most - least > 0.9, "not in step: {moved:?}");

    assert_eq!(draws(&view), 1, "a hundred posts in one draw");
}

/// A trunk with sixty leaves around its top, all parts of one model set to sway as a
/// whole: `LEAST_COPIES` and more of one mesh, so they're copies.
fn tree(view: &mut Drawing) -> Entity {
    let world = view.app.world_mut();
    let [trunk, leaf] = [Vec3::new(0.2, 3.0, 0.2), Vec3::splat(0.2)].map(|size| world.resource_mut::<Assets<Mesh>>().add(Cuboid::from_size(size)));
    let [red, green] =
        [RED, Color::linear_rgb(0.0, 0.9, 0.0)].map(|base_color| world.resource_mut::<Assets<NosMaterial>>().add(NosMaterial { base_color, ..default() }));
    let mut scene = World::new();
    let root = scene.spawn((Transform::default(), Visibility::default())).id();
    let mut add = |name: &'static str, mesh: &Handle<Mesh>, material: &Handle<NosMaterial>, at: Vec3| {
        let part = (Name::new(name), Mesh3d(mesh.clone()), MeshMaterial3d(material.clone()), Transform::default(), Visibility::default());
        scene.spawn((ChildOf(root), Transform::from_translation(at), Visibility::default())).with_child(part);
    };
    add("Trunk", &trunk, &red, Vec3::Y * 1.5);
    (0..60).for_each(|i| add("Leaf", &leaf, &green, Vec3::new(0.0, 3.1, i as f32 * 0.001)));
    let scene = world.resource_mut::<Assets<Scene>>().add(Scene::new(scene));
    let kind = ObjectKind::Model { path: "none.glb".into(), animated: false, autoplay: None };
    let at = Transform::from_xyz(0.0, -1.5, -6.0);
    world.spawn((LevelObject(kind), SceneRoot(scene), at, Visibility::default(), sways(0.5, false))).id()
}

#[test]
fn the_leaves_of_a_tree_stay_on_it_though_they_are_copies() {
    let mut view = windy_view();
    let object = tree(&mut view);
    let green = |image: &Image| -> Vec<bool> { pixels(image).iter().map(|c| c.green > 0.02 && c.red < 0.3 * c.green).collect() };
    // The leaves are 1.6 m above the middle of the view, the trunk's top just below.
    let (leaf_row, trunk_row) = (32, 35);
    set_wind(&mut view, 0.0);
    let still = view.draw();
    assert!((middle(&green(&still), leaf_row) - middle(&red(&still), trunk_row)).abs() < 1.0);
    set_wind(&mut view, 3.0);
    blow_for(&mut view, 1.3);
    let blown = view.draw();
    let [leaves, trunk] = [(green(&blown), leaf_row), (red(&blown), trunk_row)].map(|(there, row)| middle(&there, row));
    assert!(trunk - middle(&red(&still), trunk_row) > 8.0, "the trunk bends");
    assert!((leaves - trunk).abs() < 3.0, "the leaves ({leaves}) are where its top is ({trunk})");
    assert!(view.app.world().get::<ModelCopies>(object).is_some_and(|copies| copies.0[0].count == 60));
    assert_eq!(draws(&view), 2, "the trunk, and all leaves in one draw");

    // With a sway of their own each is held at its own origin, in its middle.
    let sway = Some(Sway { distance: 0.5, speed: 0.5, painted: false });
    view.app.world_mut().entity_mut(object).insert(CopyChoices(vec![CopySettings { mesh: "Leaf".into(), sway, ..default() }]));
    let leaves = middle(&green(&view.draw()), leaf_row);
    assert!((leaves - middle(&green(&still), leaf_row)).abs() < 3.0, "{leaves}");
}

/// How many draws the surfaces of the last picture took.
fn draws(view: &Drawing) -> usize {
    let phases = view.app.sub_app(RenderApp).world().resource::<ViewBinnedRenderPhases<Opaque3d>>();
    phases
        .values()
        .map(|phase| {
            let many = phase.multidrawable_meshes.values().map(|meshes| meshes.len()).sum::<usize>();
            many + phase.batchable_meshes.len() + phase.unbatchable_meshes.len()
        })
        .sum()
}
