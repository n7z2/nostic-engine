//! The Apartment's `LightPattern` (roadmap item 49 part a4c2): a lamp taken through its
//! steps, colours and offsets while playing, a Baked one left as it is, and Stop putting
//! both back as placed; also on a lamp's light component (a4c3).

use apartment::{ApartmentPlugin, LightPattern, LightStep};
use apartment_tests::test_app_with;
use bevy::prelude::*;
use nos_engine::{
    game_state::write_game_component,
    level::{Level, LevelCommand, LevelObjectData, LevelPlugin},
    prelude::{demo_level, NosPointLight},
    testing::{run, stop, until_loaded},
    EngineMode,
};

/// A test app with the Apartment's Rust game code, as the editor opens a level.
fn editor_app() -> App {
    let mut app = test_app_with(60.0, (ApartmentPlugin, LevelPlugin));
    app.init_asset::<bevy::gltf::Gltf>().init_resource::<nos_engine::bake::BakeCountdown>();
    stop(&mut app);
    app
}

/// A lamp called `name` with `pattern`, a light as the engine's demo level's `like` is.
fn lamp(name: &str, like: &str, pattern: &LightPattern) -> LevelObjectData {
    let demo = demo_level();
    let kind = demo.objects.iter().find(|object| object.name == like).expect("in the demo level").kind.clone();
    let mut lamp = LevelObjectData::new(name, Transform::from_xyz(0.0, 2.0, 0.0), kind);
    lamp.game_components.insert("LightPattern".into(), write_game_component(pattern.as_partial_reflect()).unwrap());
    lamp
}

fn named(app: &mut App, name: &str) -> Entity {
    let mut objects = app.world_mut().query::<(Entity, &Name)>();
    objects.iter(app.world()).find(|(_, own)| own.as_str() == name).map(|(object, _)| object).expect(name)
}

fn lamp_of(app: &App, object: Entity) -> (NosPointLight, Transform) {
    (app.world().get::<NosPointLight>(object).expect("a light").clone(), *app.world().get::<Transform>(object).unwrap())
}

/// While playing, a lamp with a pattern is as bright as each step says, in each of its
/// colours and at each of its offsets in turn, half a second each; a Baked lamp with the
/// same pattern stays as it is; Stop puts the lamp and its pattern back as placed, and
/// the next Play goes through its steps from the first again.
#[test]
fn a_light_pattern_takes_its_lamp_through_its_steps_and_stop_puts_it_back() {
    let (red, blue) = (Color::srgb(1.0, 0.0, 0.0), Color::srgb(0.0, 0.0, 1.0));
    let mut pattern = LightPattern::default();
    pattern.step_time = 0.5;
    pattern.steps = vec![LightStep::On, LightStep::Off, LightStep::Dim { share: 0.5 }];
    pattern.colours = vec![red, blue];
    pattern.offsets = vec![Vec3::ZERO, Vec3::new(0.0, -0.1, 0.0)];
    // First: the game's types it's written with (a colour as the level writes it).
    let mut app = editor_app();
    let mut level = Level::empty("Lamps");
    level.objects.push(lamp("Bulb", "Torch (dynamic)", &pattern));
    level.objects.push(lamp("Baked Bulb", "Blue Lamp (baked)", &pattern));
    app.world_mut().send_event(LevelCommand::Replace(level));
    app.update();
    let (bulb, baked) = (named(&mut app, "Bulb"), named(&mut app, "Baked Bulb"));
    assert_eq!(app.world().get::<LightPattern>(bulb), Some(&pattern), "read from the level");
    let (placed, place) = lamp_of(&app, bulb);
    let baked_as_placed = lamp_of(&app, baked);

    for _ in 0..2 {
        app.world_mut().resource_mut::<NextState<EngineMode>>().set(EngineMode::Playing);
        app.update();
        until_loaded(&mut app);
        let steps = [(1.0, red, Vec3::ZERO), (0.0, blue, Vec3::new(0.0, -0.1, 0.0)), (0.5, red, Vec3::ZERO)];
        for (i, (share, colour, offset)) in steps.into_iter().enumerate() {
            run(&mut app, if i == 0 { 0.25 } else { 0.5 });
            let (light, now) = lamp_of(&app, bulb);
            assert_eq!(app.world().get::<LightPattern>(bulb).unwrap().step_now(), i);
            assert!((light.intensity - placed.intensity * share).abs() < 1e-5, "step {i}: {} of {}", light.intensity, placed.intensity);
            assert_eq!(light.color, colour, "step {i}");
            assert!(now.translation.distance(place.translation + offset) < 1e-5, "step {i}: {now:?}");
            assert_eq!(lamp_of(&app, baked), baked_as_placed, "a Baked lamp's light is in the level");
        }

        stop(&mut app);
        assert_eq!(lamp_of(&app, bulb), (placed.clone(), place), "put back as placed");
        assert_eq!(app.world().get::<LightPattern>(bulb), Some(&pattern));
    }
}

/// A step lasts as long as the next of its pattern's holds says, round again after the
/// last, Step Time where that's none (and without holds); counted on past the last; a
/// lamp in play stays at a step as long as its hold.
#[test]
fn a_step_lasts_as_long_as_its_hold_says() {
    let mut pattern = LightPattern::default();
    pattern.step_time = 0.5;
    let at = |pattern: &LightPattern, going: f32| {
        let mut at = pattern.clone();
        at.going = going;
        at.step_now()
    };
    assert_eq!([0.0, 0.49, 0.51, 1.2].map(|going| at(&pattern, going)), [0, 0, 1, 2], "Step Time without holds");
    pattern.holds = vec![Some(1.0), None];
    assert_eq!((pattern.hold_of(0), pattern.hold_of(1), pattern.hold_of(2), pattern.hold_of(3)), (1.0, 0.5, 1.0, 0.5));
    assert_eq!([0.0, 0.9, 1.1, 1.6, 2.4, 2.6, 3.1].map(|going| at(&pattern, going)), [0, 0, 1, 2, 2, 3, 4], "a round is 1.5 s");

    pattern.steps = vec![LightStep::Off, LightStep::On];
    let mut app = editor_app();
    let mut level = Level::empty("Lamps");
    level.objects.push(lamp("Bulb", "Torch (dynamic)", &pattern));
    app.world_mut().send_event(LevelCommand::Replace(level));
    app.update();
    let bulb = named(&mut app, "Bulb");
    let (placed, _) = lamp_of(&app, bulb);
    app.world_mut().resource_mut::<NextState<EngineMode>>().set(EngineMode::Playing);
    app.update();
    until_loaded(&mut app);
    for (after, share) in [(0.25, 0.0), (0.5, 0.0), (0.5, 1.0), (0.5, 0.0)] {
        run(&mut app, after);
        let (light, _) = lamp_of(&app, bulb);
        assert!((light.intensity - placed.intensity * share).abs() < 1e-5, "{} of {} after {after}", light.intensity, placed.intensity);
    }
    stop(&mut app);
}

/// A pattern on the light component of a lamp (a model with a light under it, a4c3): the
/// component's light and place stepped while playing, the object's own place left; Stop
/// puts both back, and the level keeps the pattern with the component.
#[test]
fn a_light_pattern_on_a_lamps_light_component_steps_that_light() {
    use nos_engine::level::{components::component_entities, level_objects, ObjectKind};
    let mut pattern = LightPattern::default();
    pattern.step_time = 0.5;
    pattern.steps = vec![LightStep::Off, LightStep::Dim { share: 0.5 }];
    pattern.offsets = vec![Vec3::ZERO, Vec3::new(0.0, 0.2, 0.0)];
    // First: the game's types it's written with.
    let mut app = editor_app();
    let mut lamp = LevelObjectData::new("Desk Lamp", Transform::from_xyz(1.0, 0.0, 0.0), ObjectKind::Empty);
    let light = lamp.add_component("Point Light").unwrap();
    lamp.components[0].transform = (&Transform::from_xyz(0.0, 0.5, 0.0)).into();
    lamp.components[0].game_components.insert("LightPattern".into(), write_game_component(pattern.as_partial_reflect()).unwrap());
    let mut level = Level::empty("Lamps");
    level.objects.push(lamp.clone());
    app.world_mut().send_event(LevelCommand::Replace(level));
    app.update();
    let object = named(&mut app, "Desk Lamp");
    let part = component_entities(app.world(), object)[0];
    assert_eq!(app.world().get::<Name>(part).map(Name::as_str), Some(light.as_str()));
    assert_eq!(app.world().get::<LightPattern>(part), Some(&pattern), "on the light, read from the level");
    assert!(app.world().get::<LightPattern>(object).is_none(), "not on the object");
    let (placed, place) = lamp_of(&app, part);
    let object_place = *app.world().get::<Transform>(object).unwrap();

    app.world_mut().resource_mut::<NextState<EngineMode>>().set(EngineMode::Playing);
    app.update();
    until_loaded(&mut app);
    for (i, (after, share, offset)) in [(0.25, 0.0, Vec3::ZERO), (0.5, 0.5, Vec3::new(0.0, 0.2, 0.0))].into_iter().enumerate() {
        run(&mut app, after);
        let (now, at) = lamp_of(&app, part);
        assert!((now.intensity - placed.intensity * share).abs() < 1e-5, "step {i}: {} of {}", now.intensity, placed.intensity);
        assert!(at.translation.distance(place.translation + offset) < 1e-5, "step {i}: {at:?}");
        assert_eq!(app.world().get::<Transform>(object), Some(&object_place), "the object stays");
    }
    stop(&mut app);
    assert_eq!(lamp_of(&app, part), (placed, place), "put back as placed");
    assert_eq!(app.world().get::<LightPattern>(part), Some(&pattern));
    let saved = level_objects(app.world_mut()).into_iter().find(|object| object.name == "Desk Lamp").unwrap();
    assert_eq!(saved.components, lamp.components, "kept with its component");
}
