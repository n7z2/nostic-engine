//! Lightmaps ([`nos_engine::lightmap`]) drawn for real ([`drawing`]): a wall lit
//! by a Baked light per pixel looks about as it does in real time once its
//! lightmap is baked, and its light then comes from the lightmap alone.

mod drawing;

use bevy::prelude::*;
use drawing::{color_at, no_effects, Drawing};
use nos_engine::{
    bake::StaticGeometry,
    lightmap::{BakeLightmapsRequest, LevelLightmaps, LightmapPlugin},
    prelude::*,
    render::LightMobility,
};

/// No sun, no light from all around, full colour.
fn dark() -> NosEnvironment {
    NosEnvironment { ambient_intensity: 0.0, sun_intensity: 0.0, color_levels: 0.0, dither: false, fog_enabled: false, ..default() }
}

/// The wall's light in the middle of the view and to its right.
fn wall(view: &mut Drawing) -> [f32; 2] {
    let picture = view.draw();
    [(0.5, 0.5), (0.8, 0.5)].map(|(x, y)| color_at(&picture, x, y).x)
}

#[test]
fn a_baked_light_is_drawn_from_its_lightmap_about_as_in_real_time() {
    let mut view = Drawing::with((dark(), no_effects()), |app| {
        app.add_plugins(LightmapPlugin);
    });
    // A grey wall 4 m ahead, and a Baked lamp 1.5 m in front of it.
    let material = NosMaterial { base_color: Color::srgb(0.5, 0.5, 0.5), ..default() };
    let wall_object = view.solid(Vec3::new(12.0, 8.0, 0.2), Vec3::new(0.0, 0.0, -4.0), material);
    view.app.world_mut().entity_mut(wall_object).insert(StaticGeometry);
    let light = NosPointLight { color: Color::WHITE, intensity: 0.6, range: 8.0, mode: LightMobility::Baked, shadows: false, shine: 0.0, ..default() };
    let lamp = view.app.world_mut().spawn((light, Transform::from_xyz(0.0, 0.0, -2.5))).id();

    let live = wall(&mut view);
    assert!(live[0] > 0.05 && live[0] < 0.9 && live[1] < live[0], "lit in real time: {live:?}");

    view.app.world_mut().send_event(BakeLightmapsRequest);
    let baked = wall(&mut view);
    assert_eq!(view.app.world().resource::<LevelLightmaps>().objects(), 1);
    for (baked, live) in baked.iter().zip(live) {
        assert!((baked / live - 1.0).abs() < 0.25, "about as in real time: {baked} against {live}");
    }

    // Its real-time light is left out on the wall: brighter, it changes nothing
    // there until baked again.
    view.app.world_mut().get_mut::<NosPointLight>(lamp).unwrap().intensity = 1.8;
    let after = wall(&mut view);
    assert!((after[0] - baked[0]).abs() < 0.01, "from the lightmap alone: {after:?} against {baked:?}");
    view.app.world_mut().send_event(BakeLightmapsRequest);
    let again = wall(&mut view);
    assert!(again[0] > baked[0] * 1.5, "baked again, brighter: {again:?} against {baked:?}");

    // A Dynamic light isn't in the lightmap: it adds to it (to the side, away from
    // the picture's top end).
    view.app.world_mut().get_mut::<NosPointLight>(lamp).unwrap().mode = LightMobility::Dynamic;
    let dynamic = wall(&mut view);
    assert!(dynamic[1] > again[1] * 1.5, "{dynamic:?} against {again:?}");
    eprintln!("live {live:?}, baked {baked:?}, brighter {after:?}, baked again {again:?}, and Dynamic {dynamic:?}");

    // Lit per vertex, no lightmap: as it was.
    let wall_mesh = view.app.world().get::<Mesh3d>(wall_object).unwrap().0.clone();
    assert!(view.app.world().resource::<Assets<Mesh>>().get(&wall_mesh).unwrap().attribute(Mesh::ATTRIBUTE_UV_1).is_some());
    view.app.insert_resource(LightingMethodOverride(Some(LightingMethod::PerVertex)));
    view.draw();
    let shown = view.app.world().get::<Mesh3d>(wall_object).unwrap().0.clone();
    assert!(view.app.world().resource::<Assets<Mesh>>().get(&shown).unwrap().attribute(Mesh::ATTRIBUTE_UV_1).is_none(), "the mesh it had");

    // Back per pixel, then gone, and baked again without it: drawn all along.
    view.app.insert_resource(LightingMethodOverride(Some(LightingMethod::PerPixel)));
    view.draw();
    view.app.world_mut().despawn(wall_object);
    view.app.world_mut().send_event(BakeLightmapsRequest);
    view.draw();
}
