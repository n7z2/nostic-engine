//! A view's picture drawn for real ([`drawing`]): what the other tests only work
//! out or ask for.

mod drawing;

use bevy::{
    core_pipeline::tonemapping::Tonemapping,
    pbr::RenderMeshInstances,
    prelude::*,
    render::RenderApp,
};
use drawing::{color_at, Drawing, no_effects, SIZE};
use nos_engine::{
    prelude::*,
    level::{LevelObject, ObjectKind},
    project::ProjectSettings,
    render::{
        lighting::{LightingMethodOverride, ShadowQuality},
        picture::tone_map,
        LightGroups,
    },
    settings::UserSettings,
};

/// No light, no fog, no colour levels, no effects.
fn dark() -> NosEnvironment {
    NosEnvironment {
        ambient_intensity: 0.0,
        sun_intensity: 0.0,
        fog_enabled: false,
        color_levels: 0.0,
        ..default()
    }
}

/// A surface whose pipeline for the picture isn't ready yet, but is for the
/// depth ambient occlusion looks at: it's only missing, not a hole through
/// what's behind it. Here it's never ready, as its shader waits for a file
/// that doesn't come.
#[test]
fn a_surface_not_ready_yet_is_no_hole() {
    let mut view = Drawing::new((dark(), no_effects()));
    view.look(|p| p.ambient_occlusion = None);
    // Behind, drawn by another shader.
    let world = view.app.world_mut();
    let mesh = world.resource_mut::<Assets<Mesh>>().add(Cuboid::new(20.0, 20.0, 0.1));
    let green = StandardMaterial { base_color: Color::linear_rgb(0.0, 0.5, 0.0), unlit: true, ..default() };
    let material = world.resource_mut::<Assets<StandardMaterial>>().add(green);
    world.spawn((Mesh3d(mesh), MeshMaterial3d(material), KeepStandardMaterial, Transform::from_xyz(0.0, 0.0, -8.0)));
    let red = NosMaterial { base_color: Color::linear_rgb(0.5, 0.0, 0.0), unlit: true, ..default() };
    view.solid(Vec3::splat(1.0), Vec3::new(0.0, 0.0, -3.0), red);
    let seen = |view: &mut Drawing| {
        let image = view.draw();
        (color_at(&image, 0.5, 0.5), color_at(&image, 0.1, 0.5))
    };
    let close = |color: Vec3, wanted: Vec3| (color - wanted).length() < 0.02;
    let (red, green) = (Vec3::X * 0.5, Vec3::Y * 0.5);
    let (middle, side) = seen(&mut view);
    assert!(close(middle, red) && close(side, green), "both there: {middle}, {side}");

    let shader = view.app.world().resource::<AssetServer>().load::<Shader>("embedded://nos_engine/render/nos_vertex_lit.wgsl");
    let change = |view: &mut Drawing, extra: &str| {
        let mut shaders = view.app.world_mut().resource_mut::<Assets<Shader>>();
        let source = include_str!("../src/render/nos_vertex_lit.wgsl");
        shaders.insert(&shader, Shader::from_wgsl(format!("{source}{extra}"), "embedded://nos_engine/render/nos_vertex_lit.wgsl"));
    };
    // Also when the view's own settings change, which needs new pipelines: not in
    // 16-bit colour without tone mapping and bloom, in it with them or with fog.
    for (name, toned, fog) in [("as it was", true, None), ("not toned", false, None), ("with fog", false, Some(1e-4)), ("as it was again", true, None)] {
        view.look(|p| p.volumetric_fog = fog);
        let mut settings = UserSettings::for_editor(&ProjectSettings::default());
        settings.choose(|s| (s.tone_mapping, s.bloom_quality) = (toned, if toned { EffectQuality::Medium } else { EffectQuality::Off }));
        settings.apply();
        view.app.insert_resource(settings);
        change(&mut view, "\n#import \"never_there.wgsl\"::nothing\nfn waits() -> f32 { return nothing(); }\n");
        let (middle, side) = seen(&mut view);
        assert_eq!(view.app.world().get::<Camera>(view.camera).unwrap().hdr, toned || fog.is_some());
        assert!(close(middle, green) && close(side, green), "{name}: what's behind it, not a hole: {middle}, {side}");
        // Ready: it's there, nothing is left out for good.
        change(&mut view, "");
        let (middle, side) = seen(&mut view);
        assert!(close(middle, red) && close(side, green), "{name}: both there: {middle}, {side}");
    }
}

/// The shader works the tone curve out as [`tone_map`] says.
#[test]
fn glowing_things_are_toned_as_worked_out_and_bloom() {
    let mut view = Drawing::new((dark(), no_effects()));
    let colour = Vec3::new(0.9, 0.1, 0.4);
    let glowing = |glow_brightness| NosMaterial {
        base_color: Color::linear_rgb(colour.x, colour.y, colour.z),
        unlit: true,
        glow_brightness,
        ..default()
    };
    let mut tube = view.solid(Vec3::new(1.0, 1.0, 0.1), Vec3::new(0.0, 0.0, -4.0), glowing(1.0));
    let mut look = |view: &mut Drawing, glow_brightness: f32| {
        view.app.world_mut().despawn(tube);
        tube = view.solid(Vec3::new(1.0, 1.0, 0.1), Vec3::new(0.0, 0.0, -4.0), glowing(glow_brightness));
        let image = view.draw();
        // On it, and beside it.
        (color_at(&image, 0.5, 0.5), color_at(&image, 0.7, 0.5))
    };
    for brightness in [0.5, 1.0, 2.0, 6.0, 40.0] {
        let (on, beside) = look(&mut view, brightness);
        let wanted = tone_map(colour * brightness, &Picture::default());
        assert!((on - wanted).abs().max_element() < 0.012, "{brightness}: {on}, worked out {wanted}");
        assert_eq!(beside, Vec3::ZERO, "no bloom yet");
    }
    view.look(|p| p.bloom = None);
    let (_, none) = look(&mut view, 0.5);
    let (_, some) = look(&mut view, 6.0);
    assert!(none.x < 0.002 && some.x > 0.008 && some.x > some.y * 2.0, "only what's bright, in its colour: {none}, {some}");

    // Lit per vertex as bright as its colour, whatever it's set to.
    view.app.insert_resource(LightingMethodOverride(Some(LightingMethod::PerVertex)));
    let (on, beside) = look(&mut view, 6.0);
    assert!((on - colour).abs().max_element() < 0.012 && beside == Vec3::ZERO, "{on}, {beside}");
}

/// A light that fades evenly lights a wall right in front of it as it does lit
/// per vertex; one that doesn't, many times more.
#[test]
fn a_light_that_fades_evenly_does_not_glare_close_by() {
    let mut view = Drawing::new((dark(), no_effects()));
    view.look(|p| p.shoulder = Some(0.0));
    let (intensity, range) = (0.2, 14.0);
    let light = NosSpotLight { color: Color::WHITE, intensity, range, angle: 30.0, shadows: false, ..default() };
    let lamp = view.app.world_mut().spawn((light, Transform::default())).id();
    let mut wall = None;
    let mut lit = |view: &mut Drawing, away: f32, evenly: bool| {
        if let Some(wall) = wall.take() {
            view.app.world_mut().despawn(wall);
        }
        wall = Some(view.solid(Vec3::new(40.0, 40.0, 0.1), Vec3::new(0.0, 0.0, -away - 0.05), default()));
        view.app.world_mut().get_mut::<NosSpotLight>(lamp).unwrap().fades_evenly = evenly;
        color_at(&view.draw(), 0.5, 0.5).x
    };
    for away in [0.5, 1.0, 4.67, 9.0] {
        let ours = intensity * (1.0 - away / range).powi(2);
        let value = lit(&mut view, away, true);
        assert!((value - ours).abs() < ours * 0.15 + 0.004, "{away} m: {value}, per vertex {ours}");
    }
    assert!(lit(&mut view, 1.0, false) > lit(&mut view, 1.0, true) * 4.0);
    let (real, even) = (lit(&mut view, 4.67, false), lit(&mut view, 4.67, true));
    assert!((real - even).abs() < even * 0.1, "a third of the way out they're alike: {real}, {even}");
}

/// Lit per pixel, a light that fades evenly follows its Fade curve as it does
/// lit per vertex; one that doesn't fade evenly has none.
#[test]
fn a_light_fades_along_its_curve_in_both_lighting_methods() {
    let mut view = Drawing::new((dark(), no_effects()));
    view.look(|p| p.shoulder = Some(0.0));
    let (intensity, range) = (0.4, 12.0);
    let light = NosSpotLight { color: Color::WHITE, intensity, range, angle: 40.0, shadows: false, fades_evenly: true, ..default() };
    let lamp = view.app.world_mut().spawn((light, Transform::default())).id();
    for away in [1.0, 4.0, 8.0] {
        let wall = view.solid(Vec3::new(40.0, 40.0, 0.1), Vec3::new(0.0, 0.0, -away - 0.05), default());
        for curve in [0.5, 1.0, 2.0, 5.0] {
            view.app.world_mut().get_mut::<NosSpotLight>(lamp).unwrap().fade_curve = curve;
            let wanted = intensity * (1.0 - away / range).powf(curve);
            for method in [LightingMethod::PerVertex, LightingMethod::PerPixel] {
                view.app.insert_resource(LightingMethodOverride(Some(method)));
                let value = color_at(&view.draw(), 0.5, 0.5).x;
                assert!((value - wanted).abs() < wanted * 0.15 + 0.004, "{method:?}, {curve} at {away} m: {value}, worked out {wanted}");
            }
        }
        view.app.world_mut().despawn(wall);
    }
    view.solid(Vec3::new(40.0, 40.0, 0.1), Vec3::new(0.0, 0.0, -4.05), default());
    let mut real = |curve: f32| {
        let mut light = view.app.world_mut().get_mut::<NosSpotLight>(lamp).unwrap();
        (light.fades_evenly, light.fade_curve) = (false, curve);
        color_at(&view.draw(), 0.5, 0.5).x
    };
    assert_eq!(real(2.0), real(8.0), "as a real lamp's, whatever its curve");
}

/// A light's Shine scales its shiny spot and nothing else.
#[test]
fn a_lights_shine_is_its_shiny_spot() {
    let mut view = Drawing::new((dark(), no_effects()));
    view.look(|p| p.shoulder = Some(0.0));
    // Its spot in the middle of a glossy wall; a tube's, of each of its parts.
    let glossy = NosMaterial { base_color: Color::linear_rgb(0.1, 0.0, 0.0), roughness: 0.4, ..default() };
    view.solid(Vec3::new(40.0, 40.0, 0.1), Vec3::new(0.0, 0.0, -3.05), glossy);
    let light = NosPointLight { color: Color::WHITE, intensity: 0.4, range: 9.0, shadows: false, bounce: 0.0, ..default() };
    let lamp = view.app.world_mut().spawn((light, Transform::default())).id();
    for length in [0.0, 1.0] {
        let mut lit = |shine: f32| {
            let mut light = view.app.world_mut().get_mut::<NosPointLight>(lamp).unwrap();
            (light.length, light.shine) = (length, shine);
            color_at(&view.draw(), 0.5, 0.5)
        };
        let (none, usual, twice) = (lit(0.0), lit(1.0), lit(2.0));
        // Only the spot is green: the wall itself is red.
        assert!(none.y < 0.001 && none.x > 0.002, "{length} m: the wall lit, without a spot: {none}");
        assert!(usual.y > 0.02 && (twice.y / usual.y - 2.0).abs() < 0.15, "{length} m: {usual}, {twice}");
        assert!((twice.x - usual.x - (usual.x - none.x)).abs() < 0.01, "{length} m: {none}, {usual}, {twice}");
        assert_eq!(lit(1.0), usual, "as it was");
    }
    // A spot light's the same: straight on, as bright as the point light's.
    view.app.world_mut().despawn(lamp);
    let light = NosSpotLight { color: Color::WHITE, intensity: 0.4, range: 9.0, shadows: false, ..default() };
    let lamp = view.app.world_mut().spawn((light, Transform::default())).id();
    let mut lit = |shine: f32| {
        view.app.world_mut().get_mut::<NosSpotLight>(lamp).unwrap().shine = shine;
        let picture = view.draw();
        (color_at(&picture, 0.5, 0.5), color_at(&picture, 0.02, 0.5))
    };
    let ((none, _), (usual, beside), (twice, _)) = (lit(0.0), lit(1.0), lit(2.0));
    assert!(none.y < 0.001 && none.x > 0.002, "the wall lit, without a spot: {none}");
    assert!(usual.y > 0.02 && (twice.y / usual.y - 2.0).abs() < 0.15, "{usual}, {twice}");
    assert!(beside.max_element() < 0.001, "outside its cone: {beside}");
}

/// A point light's Bounce scales what comes back from the room: all a wall gets
/// that faces away from it.
#[test]
fn a_lights_bounce_is_what_comes_back_per_pixel() {
    let mut view = Drawing::new((dark(), no_effects()));
    view.look(|p| p.shoulder = Some(0.0));
    view.solid(Vec3::new(40.0, 40.0, 0.1), Vec3::new(0.0, 0.0, -3.0), default());
    let light = NosPointLight { color: Color::WHITE, intensity: 1.0, range: 8.0, shadows: false, ..default() };
    let lamp = view.app.world_mut().spawn((light, Transform::from_xyz(0.0, 0.0, -5.0))).id();
    for length in [0.0, 1.0] {
        let mut lit = |bounce: f32| {
            let mut light = view.app.world_mut().get_mut::<NosPointLight>(lamp).unwrap();
            (light.length, light.bounce) = (length, bounce);
            color_at(&view.draw(), 0.5, 0.5).x
        };
        let (none, usual, threefold) = (lit(0.0), lit(1.0), lit(3.0));
        assert!(none < 0.001 && usual > 0.05, "{length} m: {none}, {usual}");
        assert!((threefold / usual - 3.0).abs() < 0.15, "{length} m: {threefold} of {usual}");
    }
}

#[derive(Clone, Copy)]
enum ShadowedBy {
    Point,
    Tube,
    Spot,
}

/// How wide the edge of a shadow down the view's middle is, in pixels, with how
/// bright its middle and the wall beside it are.
fn shadow_edge(view: &mut Drawing) -> (usize, f32, f32) {
    let picture = view.draw();
    let row: Vec<f32> = (SIZE.x / 2..SIZE.x - 2).map(|x| color_at(&picture, (x as f32 + 0.5) / SIZE.x as f32, 0.5).x).collect();
    let lit = row.iter().copied().fold(0.0, f32::max);
    let first = |share: f32| row.iter().position(|value| *value > lit * share).unwrap();
    (first(0.9) - first(0.1), row[0], lit)
}

/// The bigger its bulb, the softer a light's shadows' edges; those of a light
/// without one as Bevy's, hard with Shadow Quality Low; and a lit surface doesn't
/// shadow itself.
#[test]
fn a_bigger_bulb_has_softer_shadows() {
    for by in [ShadowedBy::Point, ShadowedBy::Tube, ShadowedBy::Spot] {
        let mut view = Drawing::new((dark(), no_effects()));
        view.look(|p| p.shoulder = Some(0.0));
        view.solid(Vec3::new(40.0, 40.0, 0.1), Vec3::new(0.0, 0.0, -4.05), default());
        // The view is behind the light, which lights nothing of the post it sees.
        let post = view.solid(Vec3::new(0.5, 8.0, 0.02), Vec3::new(0.0, 0.0, -2.5), NosMaterial { base_color: Color::BLACK, ..default() });
        let place = Transform::from_xyz(0.0, 0.0, -1.0);
        let lamp = match by {
            ShadowedBy::Spot => {
                let light = NosSpotLight { color: Color::WHITE, intensity: 0.3, range: 12.0, angle: 60.0, fades_evenly: true, ..default() };
                view.app.world_mut().spawn((light, place)).id()
            }
            // A tube up and down, so along the post: only its thickness is across.
            ShadowedBy::Point | ShadowedBy::Tube => {
                let length = if matches!(by, ShadowedBy::Tube) { 0.6 } else { 0.0 };
                let up = place.with_rotation(Quat::from_rotation_z(std::f32::consts::FRAC_PI_2));
                let light = NosPointLight { color: Color::WHITE, intensity: 0.3, range: 12.0, length, fades_evenly: true, bounce: 0.0, ..default() };
                view.app.world_mut().spawn((light, up)).id()
            }
        };
        let with = |view: &mut Drawing, bulb: f32| {
            let mut light = view.app.world_mut().entity_mut(lamp);
            if let Some(mut light) = light.get_mut::<NosPointLight>() {
                light.bulb_size = bulb;
            } else {
                light.get_mut::<NosSpotLight>().unwrap().bulb_size = bulb;
            }
            shadow_edge(view)
        };
        let name = ["point", "tube", "spot"][by as usize];
        let (usual, dark, lit) = with(&mut view, 0.0);
        assert!(dark < 0.005 && lit > 0.05 && usual <= 3, "{name}: {usual} pixels, {dark} to {lit}");
        let (small, small_dark, small_lit) = with(&mut view, 0.1);
        let (big, big_dark, big_lit) = with(&mut view, 0.3);
        assert!(small > usual && big > small * 2, "{name}: {usual}, {small}, {big} pixels");
        // As far from the post as the post is from the light: its edge is as wide
        // as the bulb, 0.3 m at 4 m from the view.
        let wide = 0.3 / 4.0 * SIZE.y as f32 / 2.0 / 30f32.to_radians().tan();
        assert!((big as f32) > wide * 0.4 && (big as f32) < wide * 1.2, "{name}: {big} of {wide} pixels");
        assert!(small_dark < 0.005 && big_dark < 0.005 && (small_lit - lit).abs() < 0.01 && (big_lit - lit).abs() < 0.01, "{name}: the middle dark, the wall lit");
        assert_eq!(with(&mut view, 0.0), (usual, dark, lit), "{name}: as it was");

        view.app.world_mut().resource_mut::<ProjectSettings>().rendering.shadow_quality = ShadowQuality::Low;
        assert!(with(&mut view, 0.3).0 <= 2, "{name}: hard edges");
        view.app.world_mut().resource_mut::<ProjectSettings>().rendering.shadow_quality = ShadowQuality::Medium;

        // Nothing in its way: the wall is as bright with any bulb, even where the
        // light only grazes it.
        view.app.world_mut().despawn(post);
        with(&mut view, 0.0);
        let point = view.draw();
        with(&mut view, 1.0);
        let bulb = view.draw();
        for (x, y) in [(0.5, 0.5), (0.05, 0.5), (0.95, 0.1), (0.3, 0.9), (0.7, 0.02)] {
            let (before, after) = (color_at(&point, x, y).x, color_at(&bulb, x, y).x);
            assert!((before - after).abs() < 0.01, "{name}: {after} of {before} at {x}, {y}");
        }
    }
}

/// A light's Bulb size widens its shiny spot.
#[test]
fn a_bigger_bulb_has_a_wider_shiny_spot() {
    let mut view = Drawing::new((dark(), no_effects()));
    view.look(|p| p.shoulder = Some(0.0));
    let glossy = NosMaterial { base_color: Color::linear_rgb(0.1, 0.0, 0.0), roughness: 0.25, ..default() };
    view.solid(Vec3::new(40.0, 40.0, 0.1), Vec3::new(0.0, 0.0, -3.05), glossy);
    let light = NosPointLight { color: Color::WHITE, intensity: 0.2, range: 9.0, shadows: false, bounce: 0.0, ..default() };
    let lamp = view.app.world_mut().spawn((light, Transform::default())).id();
    // Only the spot is green.
    let mut wide = |bulb: f32| {
        view.app.world_mut().get_mut::<NosPointLight>(lamp).unwrap().bulb_size = bulb;
        let picture = view.draw();
        let row: Vec<f32> = (0..SIZE.x).map(|x| color_at(&picture, (x as f32 + 0.5) / SIZE.x as f32, 0.5).y).collect();
        let most = row.iter().copied().fold(0.0, f32::max);
        row.iter().filter(|value| **value > most / 2.0).count()
    };
    let (point, bulb) = (wide(0.0), wide(1.0));
    assert!(bulb as f32 > point as f32 * 1.4, "{point}, {bulb} pixels");
    assert_eq!(wide(0.0), point, "as it was");
}

/// A light's Shadow offset lets its light through what's thinner.
#[test]
fn a_shadow_starts_where_its_offset_says() {
    let mut view = Drawing::new((dark(), no_effects()));
    view.look(|p| p.shoulder = Some(0.0));
    view.solid(Vec3::new(40.0, 40.0, 0.1), Vec3::new(0.0, 0.0, -4.05), default());
    // 10 cm in front of the wall, and black: its shadow is seen beside it.
    view.solid(Vec3::new(1.0, 8.0, 0.02), Vec3::new(0.0, 0.0, -3.9), NosMaterial { base_color: Color::BLACK, ..default() });
    let light = NosPointLight { color: Color::WHITE, intensity: 0.3, range: 12.0, bounce: 0.0, fades_evenly: true, ..default() };
    let lamp = view.app.world_mut().spawn((light, Transform::from_xyz(-3.0, 0.0, -2.0))).id();
    let mut beside = |offset: f32| {
        view.app.world_mut().get_mut::<NosPointLight>(lamp).unwrap().shadow_offset = offset;
        // 5 cm past its edge on the wall.
        color_at(&view.draw(), 0.5 + 0.56 / 4.0 / 2.0 / (30f32.to_radians().tan() * 4.0 / 3.0), 0.5).x
    };
    let (usual, through) = (beside(0.04), beside(0.4));
    assert!(usual < 0.005 && through > 0.03, "{usual}, {through}");
    assert_eq!(beside(0.04), usual, "as it was");
}

/// Light groups: a light lights only what shares one with it, whichever kind it is
/// and the lighting method; with the groups they all have, as without any.
fn lights_only_its_groups(view: &mut Drawing, method: LightingMethod) {
    view.look(|p| p.shoulder = Some(0.0));
    view.app.insert_resource(LightingMethodOverride(Some(method)));
    let [left, right] = [-0.8, 0.8].map(|x| view.solid(Vec3::new(1.0, 1.0, 0.1), Vec3::new(x, 0.0, -3.0), default()));
    let both = |view: &mut Drawing| {
        let picture = view.draw();
        [0.3, 0.7].map(|x| color_at(&picture, x, 0.5).x)
    };
    for kind in ["point", "tube", "spot", "added spot"] {
        let light = NosPointLight { color: Color::WHITE, intensity: 0.4, range: 9.0, mode: LightMobility::Dynamic, ..default() };
        let lamp = match kind {
            "added spot" => view.app.world_mut().spawn((NosSpotLight { color: Color::WHITE, intensity: 0.4, range: 9.0, angle: 60.0, ..default() }, Transform::default())).id(),
            "spot" => view.app.world_mut().spawn((NosPointLight { angle: Some(60.0), ..light }, Transform::default())).id(),
            "tube" => view.app.world_mut().spawn((NosPointLight { length: 1.0, ..light }, Transform::default())).id(),
            _ => view.app.world_mut().spawn((light, Transform::default())).id(),
        };
        let in_groups = |view: &mut Drawing, groups: LightGroups| {
            let mut lamp = view.app.world_mut().entity_mut(lamp);
            if let Some(mut light) = lamp.get_mut::<NosPointLight>() {
                light.groups = groups;
            } else {
                lamp.get_mut::<NosSpotLight>().unwrap().groups = groups;
            }
        };
        let (first, second) = (LightGroups::default(), LightGroups::new(false, true, false));
        let usual = both(view);
        assert!(usual[0] > 0.02 && (usual[0] - usual[1]).abs() < 0.02, "{method:?}, {kind}: {usual:?}");
        let dark = |value: f32| value < 0.001;

        view.app.world_mut().entity_mut(right).insert(second);
        let one = both(view);
        assert!(one[0] == usual[0] && dark(one[1]), "{method:?}, {kind} in 1, the right one in 2: {one:?}, {usual:?}");
        // Moved a little, so sent to the graphics card anew.
        view.app.world_mut().get_mut::<Transform>(right).unwrap().translation.y = 0.01;
        assert!(dark(both(view)[1]), "{method:?}, {kind}: after it moved");
        view.app.world_mut().get_mut::<Transform>(right).unwrap().translation.y = 0.0;
        in_groups(view, second);
        let other = both(view);
        assert!(dark(other[0]) && other[1] == usual[1], "{method:?}, {kind} in 2: {other:?}, {usual:?}");
        in_groups(view, LightGroups::new(true, true, false));
        assert_eq!(both(view), usual, "{method:?}, {kind} in both");
        in_groups(view, LightGroups::new(false, false, true));
        assert!(both(view).into_iter().all(dark), "{method:?}, {kind} in 3");
        for (groups, lit) in [(LightGroups::new(true, true, true), true), (LightGroups::new(false, false, false), false)] {
            view.app.world_mut().entity_mut(right).insert(groups);
            assert_eq!(!dark(both(view)[1]), lit, "{method:?}, {kind} in 3, the right one in {groups:?}");
        }
        in_groups(view, first);
        view.app.world_mut().entity_mut(right).remove::<LightGroups>();
        assert_eq!(both(view), usual, "{method:?}, {kind}: as it was");
        view.app.world_mut().despawn(lamp);
    }

    // What's attached to an object has its own groups, a mere part of it its own.
    let light = NosPointLight { color: Color::WHITE, intensity: 0.4, range: 9.0, mode: LightMobility::Dynamic, ..default() };
    let lamp = view.app.world_mut().spawn((light, Transform::default())).id();
    let world = view.app.world_mut();
    world.entity_mut(right).insert((LevelObject(ObjectKind::Empty), LightGroups::new(false, true, false)));
    world.entity_mut(left).insert((ChildOf(right), Transform::from_xyz(-1.6, 0.0, 0.0)));
    assert!(both(view).into_iter().all(|value| value < 0.001), "{method:?}: a part goes with it");
    view.app.world_mut().entity_mut(left).insert(LevelObject(ObjectKind::Empty));
    let attached = both(view);
    assert!(attached[0] > 0.02 && attached[1] < 0.001, "{method:?}: attached to it: {attached:?}");
    view.app.world_mut().despawn(lamp);
    view.app.world_mut().despawn(right);
}

#[test]
fn a_light_lights_only_its_groups_in_both_lighting_methods() {
    let mut view = Drawing::new((dark(), no_effects()));
    for method in [LightingMethod::PerVertex, LightingMethod::PerPixel] {
        lights_only_its_groups(&mut view, method);
    }
}

/// The same as on a graphics card that can't work out itself what to draw: Bevy
/// keeps meshes another way there.
#[test]
fn a_light_lights_only_its_groups_on_an_older_graphics_card() {
    let mut view = Drawing::with_meshes_sent_whole((dark(), no_effects()));
    for method in [LightingMethod::PerVertex, LightingMethod::PerPixel] {
        lights_only_its_groups(&mut view, method);
    }
    let meshes = view.app.sub_app(RenderApp).world().resource::<RenderMeshInstances>();
    assert!(matches!(meshes, RenderMeshInstances::CpuBuilding(_)), "or this is the same as the other test");
}

/// Something in other groups than a light still stops its light, as in Unreal.
#[test]
fn shadows_do_not_ask_about_light_groups() {
    let mut view = Drawing::new((dark(), no_effects()));
    view.look(|p| p.shoulder = Some(0.0));
    view.solid(Vec3::new(40.0, 40.0, 0.1), Vec3::new(0.0, 0.0, -4.05), default());
    let board = view.solid(Vec3::new(1.0, 8.0, 0.02), Vec3::new(0.0, 0.0, -3.9), default());
    view.app.world_mut().entity_mut(board).insert(LightGroups::new(false, true, false));
    let light = NosPointLight { color: Color::WHITE, intensity: 0.3, range: 12.0, bounce: 0.0, fades_evenly: true, ..default() };
    view.app.world_mut().spawn((light, Transform::from_xyz(-3.0, 0.0, -2.0)));
    // The board, and the wall 5 cm past its edge.
    let mut both = || {
        let picture = view.draw();
        [0.5, 0.5 + 0.56 / 4.0 / 2.0 / (30f32.to_radians().tan() * 4.0 / 3.0)].map(|x| color_at(&picture, x, 0.5).x)
    };
    let with = both();
    assert!(with[0] < 0.001, "in another group: {with:?}");
    assert!(with[1] < 0.005, "in its shadow: {with:?}");
    view.app.world_mut().despawn(board);
    let picture = view.draw();
    let without = color_at(&picture, 0.5 + 0.56 / 4.0 / 2.0 / (30f32.to_radians().tan() * 4.0 / 3.0), 0.5).x;
    assert!(without > 0.03, "{without}");
}

/// A camera that starts to draw (a cut to another one, the editor's while a
/// level plays) has the lights' shadows from its very first picture on, the
/// sun's and a lamp's alike: no flash of a level with none.
#[test]
fn a_new_cameras_first_picture_has_shadows() {
    let sun = NosEnvironment { sun_intensity: 1.0, sun_direction: Vec3::new(0.0, 0.0, -1.0), sun_shadows: true, ..dark() };
    for (name, environment, lamp) in [("sun", sun, false), ("lamp", dark(), true)] {
        let mut view = Drawing::new((environment, no_effects()));
        let white = || NosMaterial { base_color: Color::WHITE, ..default() };
        view.solid(Vec3::new(20.0, 20.0, 0.1), Vec3::new(0.0, 0.0, -6.0), white());
        // Between the light and the wall, seen beside its shadow.
        view.solid(Vec3::new(1.0, 1.0, 0.1), Vec3::new(0.0, 0.0, -3.0), white());
        if lamp {
            let light = NosPointLight { intensity: 4.0, range: 20.0, shadows: true, ..default() };
            view.app.world_mut().spawn((light, Transform::from_xyz(0.0, 0.0, 0.5)));
        }
        view.draw();
        let world = view.app.world_mut();
        let mut first = world.get_mut::<Camera>(view.camera).unwrap();
        let camera = Camera { is_active: true, ..first.clone() };
        first.is_active = false;
        let projection = world.get::<Projection>(view.camera).unwrap().clone();
        // Off to the side, so the wall's shadow shows past the box.
        let place = Transform::from_xyz(3.0, 0.0, 0.0).looking_at(Vec3::new(0.0, 0.0, -6.0), Vec3::Y);
        view.camera = world.spawn((Camera3d::default(), camera, projection, Msaa::Off, Tonemapping::None, place)).id();

        let at_first = view.next_frame();
        let later = view.draw();
        let (shadow, lit) = (color_at(&later, 0.5, 0.5).x, color_at(&later, 0.9, 0.5).x);
        assert!(shadow < lit * 0.5, "{name}: the middle of the wall is in shadow: {shadow}, {lit} beside it");
        let most = (0..SIZE.x * SIZE.y)
            .map(|i| {
                let at = |image: &Image| image.get_color_at(i % SIZE.x, i / SIZE.x).unwrap().to_linear().red;
                (at(&at_first) - at(&later)).abs()
            })
            .fold(0.0, f32::max);
        assert!(most < 0.02, "{name}: the first picture as the later ones: {most} off");
    }
}
