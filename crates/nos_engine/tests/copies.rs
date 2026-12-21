//! Many copies of a mesh in a model (`copies`), drawn for real ([`drawing`]).

mod drawing;

use bevy::{
    core_pipeline::core_3d::Opaque3d,
    prelude::*,
    render::{render_phase::ViewBinnedRenderPhases, RenderApp},
};
use drawing::{color_at, Drawing, no_effects, SIZE};
use nos_engine::{
    bake::{BakeCountdown, BakePlugin, StaticGeometry},
    copies::CopiesPlugin,
    level::{LevelObject, ObjectKind},
    prelude::*,
    render::lighting::LightingMethodOverride,
};

/// Lit by a sun behind the camera.
fn environment() -> NosEnvironment {
    NosEnvironment {
        ambient_color: Color::WHITE,
        ambient_intensity: 0.2,
        sun_direction: Vec3::NEG_Z,
        sun_color: Color::WHITE,
        sun_intensity: 0.5,
        fog_enabled: false,
        color_levels: 0.0,
        ..default()
    }
}

/// A view of things with copies, or parts hidden with distance.
fn view_with_copies() -> Drawing {
    let mut view = Drawing::new((environment(), no_effects()));
    BakePlugin.build(&mut view.app);
    CopiesPlugin.build(&mut view.app);
    view
}

/// A wall of ten by ten tiles of one mesh, 11 m wide and high and 10 m in front,
/// a model as it's placed in a level.
fn wall_of_copies(view: &mut Drawing) -> Entity {
    wall_of_tiles(view, 1.1, 0.0)
}

/// Ten by ten tiles of `size`, their middle `right` of the view's.
fn wall_of_tiles(view: &mut Drawing, size: f32, right: f32) -> Entity {
    let world = view.app.world_mut();
    let mesh = world.resource_mut::<Assets<Mesh>>().add(Cuboid::new(size, size, 0.2));
    let material = world.resource_mut::<Assets<NosMaterial>>().add(NosMaterial::default());
    let mut scene = World::new();
    let root = scene.spawn((Transform::default(), Visibility::default())).id();
    for i in 0..100 {
        let at = Vec3::new(((i % 10) as f32 - 4.5) * size + right, ((i / 10) as f32 - 4.5) * size, -10.0);
        let part = (Name::new("Tile"), Mesh3d(mesh.clone()), MeshMaterial3d(material.clone()), Transform::default(), Visibility::default());
        scene.spawn((ChildOf(root), Transform::from_translation(at), Visibility::default())).with_child(part);
    }
    let scene = world.resource_mut::<Assets<Scene>>().add(Scene::new(scene));
    let kind = ObjectKind::Model { path: "none.glb".into(), animated: false, autoplay: None };
    world.spawn((LevelObject(kind), StaticGeometry, SceneRoot(scene), Transform::default(), Visibility::default())).id()
}

fn hide(view: &mut Drawing, object: Entity, hide: Option<HideDistance>) {
    let settings = CopySettings { mesh: "Tile".into(), hide, ..default() };
    view.app.world_mut().entity_mut(object).insert(CopyChoices(vec![settings]));
}

/// Where something is drawn, the background being black.
fn drawn(image: &Image) -> Vec<bool> {
    let pixels = (0..SIZE.y).flat_map(|y| (0..SIZE.x).map(move |x| (x, y)));
    pixels.map(|(x, y)| image.get_color_at(x, y).unwrap().to_linear().green > 0.01).collect()
}

fn share(drawn: &[bool]) -> f32 {
    drawn.iter().filter(|there| **there).count() as f32 / drawn.len() as f32
}

#[test]
fn copies_are_one_draw_and_thin_out_with_distance() {
    let mut view = view_with_copies();
    let object = wall_of_copies(&mut view);
    let all = share(&drawn(&view.draw()));
    assert!((0.6..0.8).contains(&all), "{all}: the wall, and black beside it");
    let phases = view.app.sub_app(RenderApp).world().resource::<ViewBinnedRenderPhases<Opaque3d>>();
    let draws: Vec<usize> = phases
        .values()
        .map(|phase| {
            let many = phase.multidrawable_meshes.values().map(|meshes| meshes.len()).sum::<usize>();
            many + phase.batchable_meshes.len() + phase.unbatchable_meshes.len()
        })
        .collect();
    assert_eq!(draws, [1], "a hundred tiles in one draw");

    hide(&mut view, object, Some(HideDistance { from: 1.0, gone: 9.0 }));
    assert_eq!(share(&drawn(&view.draw())), 0.0, "all too far");
    hide(&mut view, object, Some(HideDistance { from: 5.0, gone: 17.0 }));
    let some = drawn(&view.draw());
    assert!((0.2..0.8).contains(&(share(&some) / all)), "{}: some of them", share(&some));
    // A tile that's going is drawn at some of its pixels: more edges along a row
    // of the picture than the tiles have.
    let edges = some.chunks(SIZE.x as usize).map(|row| row.windows(2).filter(|w| w[0] != w[1]).count()).max();
    assert!(edges > Some(20), "{edges:?}");
    // With ambient occlusion the depth is drawn before. Pixels that fade out must
    // be left out there too, or they'd be holes; and no others.
    view.look(|picture| picture.ambient_occlusion = Some(1.0));
    let with_depth = drawn(&view.draw());
    assert!(with_depth == some, "{} other pixels", with_depth.iter().zip(&some).filter(|(a, b)| a != b).count());

    hide(&mut view, object, None);
    assert_eq!(share(&drawn(&view.draw())), all);
}

#[test]
fn copies_lit_per_vertex_are_as_bright_as_a_baked_wall_beside_them() {
    let mut view = view_with_copies();
    view.app.insert_resource(LightingMethodOverride(Some(LightingMethod::PerVertex)));
    wall_of_copies(&mut view);
    let baked = view.solid(Vec3::new(3.0, 3.0, 0.2), Vec3::new(7.2, 0.0, -10.0), NosMaterial::default());
    view.app.world_mut().entity_mut(baked).insert(StaticGeometry);
    view.draw();
    view.app.world_mut().resource_mut::<BakeCountdown>().0 = Some(1);
    nos_engine::testing::until_baked(&mut view.app);
    let image = view.draw();
    let (copy, wall) = (color_at(&image, 0.3, 0.5).y, color_at(&image, 0.93, 0.5).y);
    assert!(wall > 0.1 && (copy / wall - 1.0).abs() < 0.2, "{copy} beside {wall}");
}

/// Bevy keeps every distance in one table and numbers it anew when one changes or
/// goes: things that didn't change must still fade by their own.
#[test]
fn other_copies_keep_their_distances_when_one_changes_or_goes() {
    let mut view = view_with_copies();
    let box_far = view.solid(Vec3::splat(0.3), Vec3::new(0.0, 4.5, -10.0), NosMaterial::default());
    let kind = ObjectKind::Model { path: "none.glb".into(), animated: false, autoplay: None };
    view.app.world_mut().entity_mut(box_far).insert((LevelObject(kind), HideBeyond(50.0)));
    view.draw();
    let walls = [-3.8, 3.8].map(|right| wall_of_tiles(&mut view, 0.7, right));
    let half = |image: &Image, right: bool| -> Vec<bool> {
        let middle = SIZE.x as usize / 2;
        let columns = if right { middle..middle * 2 } else { 0..middle };
        drawn(image).chunks(SIZE.x as usize).skip(SIZE.y as usize / 5).flat_map(|row| row[columns.clone()].to_vec()).collect()
    };
    let distances = HideDistance { from: 5.0, gone: 17.0 };
    for wall in walls {
        hide(&mut view, wall, Some(distances));
    }
    let before = view.draw();
    let both = [false, true].map(|right| half(&before, right));
    assert!(both.iter().all(|half| (0.1..0.5).contains(&share(half))), "some of each wall");

    view.app.world_mut().entity_mut(box_far).despawn();
    let without = view.draw();
    let same = [false, true].map(|right| half(&without, right) == both[right as usize]);
    assert_eq!(same, [true; 2], "left and right wall, something else gone");
    for changed in [0, 1] {
        hide(&mut view, walls[changed], Some(HideDistance { from: 10.0, gone: 40.0 }));
        let after = view.draw();
        assert!(half(&after, changed == 1) != both[changed], "the one that changed");
        assert!(half(&after, changed == 0) == both[1 - changed], "{changed} changed, and the other too");
        hide(&mut view, walls[changed], Some(distances));
        assert!([false, true].map(|right| half(&view.draw(), right)) == both, "{changed} set back");
    }
}
