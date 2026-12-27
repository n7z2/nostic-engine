//! The Apartment's first game code written as plain Bevy (roadmap item 49): its
//! `Swing` component saved with a level and read back as the editor opens and saves
//! it, swinging its object while playing, and put back by Stop.

use apartment::{ApartmentPlugin, Swing};
use apartment_tests::test_app_with;
use bevy::prelude::*;
use nos_engine::{
    level::{Level, LevelCommand, LevelObjectData, LevelPlugin, ObjectKind},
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

/// The door's Swing as `door_level` places it, shut.
fn as_placed() -> Swing {
    let mut swing = Swing::default();
    (swing.angle, swing.speed) = (90.0, 180.0);
    swing
}

fn swing_of(app: &mut App) -> (Entity, Swing, Transform) {
    let mut doors = app.world_mut().query::<(Entity, &Swing, &Transform)>();
    let (door, swing, place) = doors.single(app.world()).expect("one object with a Swing");
    (door, swing.clone(), *place)
}

/// A level with a door that swings: its Swing as the level writes it.
fn door_level() -> Level {
    let mut door = LevelObjectData::new("Door", Transform::from_xyz(2.0, 1.0, 0.0), ObjectKind::Empty);
    door.game_components.insert("Swing".into(), "(open: false, angle: 90.0, speed: 180.0, hinge: 0.5)".into());
    let mut level = Level::empty("Swing");
    level.objects.push(door);
    level
}

/// The Swing opened from its file as written, saved by the editor's Save, and that file
/// opened again: the same values each time, and the same file saved again.
#[test]
fn a_swing_is_saved_with_the_level_and_read_back() {
    let dir = std::env::temp_dir().join(format!("apartment_swing_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (written, saved, again) = (dir.join("Written.level.ron"), dir.join("Saved.level.ron"), dir.join("Again.level.ron"));
    door_level().save(&written).unwrap();

    let mut app = editor_app();
    for (from, to) in [(&written, &saved), (&saved, &again)] {
        app.world_mut().send_event(LevelCommand::Load(from.clone()));
        app.update();
        let (_, swing, _) = swing_of(&mut app);
        assert_eq!(swing, as_placed(), "opened from {from:?}");
        app.world_mut().send_event(LevelCommand::Save(to.clone()));
        app.update();
    }
    let (saved, again) = (std::fs::read_to_string(&saved).unwrap(), std::fs::read_to_string(&again).unwrap());
    let _ = std::fs::remove_dir_all(&dir);
    assert!(saved.contains("game_components") && saved.contains("\"Swing\""), "{saved}");
    // The same but for the level's name, which is its file's.
    assert_eq!(saved.replace("name: \"Saved\"", "name: \"Again\""), again);
}

/// While playing, a Swing opened by game code turns its object round its hinge, as
/// far as its angle; Stop puts the object and its Swing back as play found them, and
/// the next Play swings it from shut again.
#[test]
fn a_swing_opens_while_playing_and_stop_puts_it_back() {
    let mut app = editor_app();
    app.world_mut().send_event(LevelCommand::Replace(door_level()));
    app.update();
    let (door, _, shut) = swing_of(&mut app);

    for _ in 0..2 {
        app.world_mut().resource_mut::<NextState<EngineMode>>().set(EngineMode::Playing);
        app.update();
        until_loaded(&mut app);
        app.world_mut().get_mut::<Swing>(door).unwrap().open = true;
        run(&mut app, 0.25);
        let (_, swing, place) = swing_of(&mut app);
        assert!(swing.opened > 30.0 && swing.opened < 60.0, "{}", swing.opened);
        assert!(!swing.is_fully_open());
        run(&mut app, 0.5);
        let (_, swing, place_open) = swing_of(&mut app);
        assert!(swing.is_fully_open(), "{}", swing.opened);
        // A quarter turn round its up, about the hinge half a metre to its side: the
        // hinge stays where it was, the object's middle swings round it.
        let hinge = shut.transform_point(Vec3::X * 0.5);
        assert!(place_open.transform_point(Vec3::X * 0.5).distance(hinge) < 1e-4);
        assert!(place_open.translation.distance(hinge + Vec3::Z * 0.5) < 1e-3, "{place_open:?}");
        assert!(place.translation.distance(shut.translation) > 0.05);

        stop(&mut app);
        let (_, swing, place) = swing_of(&mut app);
        assert_eq!(swing, as_placed());
        assert!(place.translation.distance(shut.translation) < 1e-5 && place.rotation.angle_between(shut.rotation) < 1e-5, "{place:?}");
    }
}
