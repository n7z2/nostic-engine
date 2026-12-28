//! The Apartment's `LampMoods` (roadmap item 49 part a4c2b): a lamp as bright as its mood
//! says while playing, a mood it hasn't got leaving it as placed, a Baked one left as it
//! is, and Stop putting it back as placed.

use std::collections::BTreeMap;

use apartment::{ApartmentPlugin, LampMoods, LightStep};
use apartment_tests::test_app_with;
use bevy::prelude::*;
use nos_engine::{
    game_state::{read_game_component, write_game_component},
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

/// A lamp called `name` with `moods`, a light as the engine's demo level's `like` is.
fn lamp(name: &str, like: &str, moods: &LampMoods) -> LevelObjectData {
    let demo = demo_level();
    let kind = demo.objects.iter().find(|object| object.name == like).expect("in the demo level").kind.clone();
    let mut lamp = LevelObjectData::new(name, Transform::from_xyz(0.0, 2.0, 0.0), kind);
    lamp.game_components.insert("LampMoods".into(), write_game_component(moods.as_partial_reflect()).unwrap());
    lamp
}

fn named(app: &mut App, name: &str) -> Entity {
    let mut objects = app.world_mut().query::<(Entity, &Name)>();
    objects.iter(app.world()).find(|(_, own)| own.as_str() == name).map(|(object, _)| object).expect(name)
}

fn brightness(app: &App, object: Entity) -> f32 {
    app.world().get::<NosPointLight>(object).expect("a light").intensity
}

/// Its moods are saved by name with the level and read back; while playing, the lamp is
/// as bright as its mood's step says, changed as game code changes the mood, as placed in
/// a mood it hasn't got; a Baked lamp stays as it is; Stop puts both back, twice.
#[test]
fn a_lamp_shines_as_its_mood_says_and_stop_puts_it_back() {
    let mut moods = LampMoods::default();
    moods.mood = "Power Cut".into();
    moods.moods = BTreeMap::from([("Calm".into(), LightStep::On), ("Power Cut".into(), LightStep::Off), ("Stalker".into(), LightStep::Dim { share: 0.25 })]);
    // First: the game's types it's written with.
    let mut app = editor_app();
    let text = write_game_component(moods.as_partial_reflect()).unwrap();
    assert!(text.contains(r#""Stalker":Dim(share:0.25)"#), "by name: {text}");
    assert_eq!(read_game_component("LampMoods", &text).unwrap().downcast_ref::<LampMoods>(), Some(&moods));

    let mut level = Level::empty("Lamps");
    level.objects.push(lamp("Bulb", "Torch (dynamic)", &moods));
    level.objects.push(lamp("Baked Bulb", "Blue Lamp (baked)", &moods));
    app.world_mut().send_event(LevelCommand::Replace(level));
    app.update();
    let (bulb, baked) = (named(&mut app, "Bulb"), named(&mut app, "Baked Bulb"));
    assert_eq!(app.world().get::<LampMoods>(bulb), Some(&moods), "read from the level");
    let (placed, baked_placed) = (brightness(&app, bulb), brightness(&app, baked));
    assert!(placed > 0.0);

    for _ in 0..2 {
        app.world_mut().resource_mut::<NextState<EngineMode>>().set(EngineMode::Playing);
        app.update();
        until_loaded(&mut app);
        for (mood, share) in [("Power Cut", 0.0), ("Stalker", 0.25), ("Calm", 1.0), ("Not One", 1.0)] {
            app.world_mut().get_mut::<LampMoods>(bulb).unwrap().mood = mood.into();
            run(&mut app, 0.1);
            assert!((brightness(&app, bulb) - placed * share).abs() < 1e-5, "{mood}: {} of {placed}", brightness(&app, bulb));
            assert_eq!(brightness(&app, baked), baked_placed, "a Baked lamp's light is in the level");
        }
        stop(&mut app);
        assert_eq!(brightness(&app, bulb), placed, "put back as placed");
        assert_eq!(app.world().get::<LampMoods>(bulb), Some(&moods));
    }
}
