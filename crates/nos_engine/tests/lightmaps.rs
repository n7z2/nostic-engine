//! Lightmaps ([`nos_engine::lightmap`]) drawn for real ([`drawing`]): a wall lit
//! by a Baked light per pixel looks about as it does in real time once its
//! lightmap is baked, and its light then comes from the lightmap alone; what
//! moves gets the light bounced off the level from the light probes baked with
//! them, and a Baked light's own light from them too, which then has no
//! real-time light.

mod drawing;

use bevy::{prelude::*, render::render_resource::WgpuLimits};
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

/// A box that moves, on a static floor, its front in the dark: the Baked spot
/// light above and behind it doesn't shine on its front, and a spot gives none
/// back from the room in real time. Once baked, the light probes give it what
/// bounces off the floor in front of it. On a weak graphics card: the probes take
/// no texture more than it allows.
#[test]
fn what_moves_gets_the_light_bounced_off_the_level_from_the_light_probes() {
    let limits = WgpuLimits { max_storage_buffers_per_shader_stage: u32::MAX, ..default() };
    let mut view = Drawing::with_limits_and((dark(), no_effects()), limits, |app| {
        app.add_plugins(LightmapPlugin);
    });
    let white = NosMaterial::default();
    for (size, at) in [(Vec3::new(12.0, 0.2, 12.0), Vec3::new(0.0, -1.1, -4.0)), (Vec3::new(12.0, 8.0, 0.2), Vec3::new(0.0, 0.0, -8.0))] {
        let object = view.solid(size, at, white.clone());
        view.app.world_mut().entity_mut(object).insert(StaticGeometry);
    }
    let moving = view.solid(Vec3::ONE, Vec3::new(0.0, -0.5, -4.0), white);
    let spot = NosPointLight { color: Color::WHITE, intensity: 2.0, range: 10.0, angle: Some(60.0), mode: LightMobility::Baked, shine: 0.0, ..default() };
    view.app.world_mut().spawn((spot, Transform::from_xyz(0.0, 1.5, -4.8).looking_to(Vec3::NEG_Y, Vec3::Z)));
    // Lights on the wall either side, so the box's part of the screen lists
    // several (it must still find the probes among them).
    for x in [-4.0, 4.0] {
        let lamp = NosPointLight { color: Color::WHITE, intensity: 1.0, range: 2.5, mode: LightMobility::Baked, shine: 0.0, ..default() };
        view.app.world_mut().spawn((lamp, Transform::from_xyz(x, 2.0, -7.0)));
    }
    // Its front, a little below the middle of the picture, once drawn with the
    // probes (Bevy makes their pipelines a frame or two after they're there).
    let front = |view: &mut Drawing, y: f32| {
        view.draw();
        color_at(&view.draw(), 0.5, y).x
    };

    let live = front(&mut view, 0.62);
    assert!(live < 0.005, "nothing reaches it yet: {live}");
    view.app.world_mut().send_event(BakeLightmapsRequest);
    let baked = front(&mut view, 0.62);
    assert!(view.app.world().resource::<LevelLightmaps>().light_probes() > 0);
    assert!(baked > 0.01 && baked < 0.5, "lit by the floor in front of it: {baked}");
    // Moved, it's lit where it is now: nearer, the floor in front of it is
    // further from the light, so less.
    view.app.world_mut().get_mut::<Transform>(moving).unwrap().translation.z = -2.5;
    let further = front(&mut view, 0.72);
    eprintln!("its front live {live}, baked {baked}, moved nearer {further}");
    assert!(further > 0.0 && further < baked, "{further} against {baked}");
}


/// A box that moves, its front lit by a Baked lamp in front of and above it. Once
/// baked, the lamp has no real-time light: the box's front takes its light from
/// the light probes, about as it was live (not dark, nor counted twice). Moved
/// since in the editor, the lamp is lit live again.
#[test]
fn what_moves_under_a_baked_lamp_gets_its_light_from_the_light_probes() {
    let limits = WgpuLimits { max_storage_buffers_per_shader_stage: u32::MAX, ..default() };
    let mut view = Drawing::with_limits_and((dark(), no_effects()), limits, |app| {
        app.add_plugins(LightmapPlugin);
    });
    let grey = NosMaterial { base_color: Color::srgb(0.5, 0.5, 0.5), ..default() };
    let floor = view.solid(Vec3::new(12.0, 0.2, 12.0), Vec3::new(0.0, -1.1, -4.0), grey.clone());
    view.app.world_mut().entity_mut(floor).insert(StaticGeometry);
    view.solid(Vec3::ONE, Vec3::new(0.0, -0.5, -4.0), grey);
    // No bounce, so the box's front gets the lamp's own light alone.
    let light = NosPointLight { color: Color::WHITE, intensity: 1.0, range: 6.0, mode: LightMobility::Baked, shine: 0.0, bounce: 0.0, ..default() };
    let lamp = view.app.world_mut().spawn((light, Transform::from_xyz(0.0, 0.5, -2.0))).id();
    let front = |view: &mut Drawing| {
        view.draw();
        color_at(&view.draw(), 0.5, 0.6).x
    };

    let live = front(&mut view);
    assert!(live > 0.05, "lit in real time: {live}");
    assert!(view.app.world().get::<PointLight>(lamp).is_some_and(|light| light.shadows_enabled));
    view.app.world_mut().send_event(BakeLightmapsRequest);
    let baked = front(&mut view);
    assert_eq!(view.app.world().resource::<LevelLightmaps>().baked_lights(), 1);
    assert!(view.app.world().get::<PointLight>(lamp).is_none(), "no real-time light, so no shadow map");
    eprintln!("the box's front live {live}, from the light probes {baked}");
    assert!(baked > live * 0.6 && baked < live * 1.4, "about as live, not twice: {baked} against {live}");

    // Moved since: lit live again, not dark.
    view.app.world_mut().get_mut::<Transform>(lamp).unwrap().translation.x = 0.3;
    let moved = front(&mut view);
    assert!(view.app.world().get::<PointLight>(lamp).is_some());
    assert!(moved > live * 0.6, "{moved}");
}
