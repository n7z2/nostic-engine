//! The level's fog with a height ([`nos_engine::render::world_light`]'s Height
//! Fog), drawn for real ([`drawing`]) in both lighting methods: thinner above its
//! height and thicker below, at most its strength.

mod drawing;

use bevy::prelude::*;
use drawing::{color_at, Drawing};
use nos_engine::{prelude::*, render::lighting::LightingMethodOverride};

/// Fog from the eye to 40 m, grey (below where tone mapping presses colours).
fn foggy() -> NosEnvironment {
    NosEnvironment {
        ambient_intensity: 0.0,
        sun_intensity: 0.0,
        fog_enabled: true,
        fog_color: Color::srgb(0.5, 0.5, 0.5),
        fog_start: 0.0,
        fog_end: 40.0,
        color_levels: 0.0,
        dither: false,
        picture: PictureSettings { bloom: Some(0.0), ambient_occlusion: Some(0.0), ..default() },
        ..default()
    }
}

/// How much fog is on a black wall 20 m ahead, high in the picture, in its
/// middle (at the eye's height) and low, with the fog's height at the eye's.
fn fog_on_the_wall(view: &mut Drawing, thinning: f32, strength: f32) -> [f32; 3] {
    let env = NosEnvironment { fog_height: 0.0, fog_thinning: thinning, fog_strength: strength, ..foggy() };
    *view.app.world_mut().resource_mut::<NosEnvironment>() = env;
    let picture = view.draw();
    [0.2, 0.5, 0.8].map(|down| color_at(&picture, 0.5, down).x)
}

#[test]
fn height_fog_is_thinner_above_its_height_and_thicker_below_in_both_lighting_methods() {
    for method in [LightingMethod::PerPixel, LightingMethod::PerVertex] {
        let mut view = Drawing::new(foggy());
        view.app.insert_resource(LightingMethodOverride(Some(method)));
        view.solid(Vec3::new(40.0, 16.0, 0.1), Vec3::new(0.0, 0.0, -20.0), NosMaterial { base_color: Color::BLACK, ..default() });

        let [high, middle, low] = fog_on_the_wall(&mut view, 0.0, 1.0);
        assert!(middle > 0.03, "{method:?}: fog on the wall: {middle}");
        assert!((high - low).abs() < 0.01, "{method:?}: as thick at every height: {high} {low}");

        let [thin_high, thin_middle, thin_low] = fog_on_the_wall(&mut view, 0.25, 1.0);
        assert!(thin_high < high * 0.8, "{method:?}: thinner above: {thin_high} against {high}");
        assert!(thin_low > low * 1.2, "{method:?}: thicker below: {thin_low} against {low}");
        assert!(thin_high < thin_middle && thin_middle < thin_low, "{method:?}: {thin_high} {thin_middle} {thin_low}");

        let [_, half, _] = fog_on_the_wall(&mut view, 0.0, 0.5);
        assert!((half / middle - 0.5).abs() < 0.08, "{method:?}: at most half: {half} against {middle}");
        let [_, none, _] = fog_on_the_wall(&mut view, 0.0, 0.0);
        assert!(none < 0.005, "{method:?}: no strength, no fog: {none}");
    }
}
