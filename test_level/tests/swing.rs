//! The Apartment's first game code written as plain Bevy (roadmap item 49): its
//! `Swing` component saved with a level and read back as the editor opens and saves
//! it, swinging its object while playing, and put back by Stop.

use apartment::{ApartmentPlugin, Lock, Swing, SwingCreak, SwingEase};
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

/// Slowing down over its last 45 degrees, a Swing takes longer to open all the way
/// than one at its speed throughout (90 degrees at 180 a second: half a second), but
/// still gets there.
#[test]
fn a_swing_that_slows_down_takes_longer_to_open() {
    let mut app = editor_app();
    let mut level = door_level();
    let door = level.objects.iter_mut().find(|object| object.name == "Door").unwrap();
    door.game_components.insert("Swing".into(), "(angle: 90.0, speed: 180.0, ease: SlowDown(over: 45.0))".into());
    app.world_mut().send_event(LevelCommand::Replace(level));
    app.update();
    let (door, swing, _) = swing_of(&mut app);
    assert_eq!(swing.ease, SwingEase::SlowDown { over: 45.0 }, "read from the level");
    app.world_mut().resource_mut::<NextState<EngineMode>>().set(EngineMode::Playing);
    app.update();
    until_loaded(&mut app);
    app.world_mut().get_mut::<Swing>(door).unwrap().open = true;
    run(&mut app, 0.6);
    let (_, swing, _) = swing_of(&mut app);
    assert!(!swing.is_fully_open() && swing.opened > 60.0, "slowing down: {}", swing.opened);
    run(&mut app, 1.0);
    assert!(swing_of(&mut app).1.is_fully_open());
}

/// Started sounds, by their file and where they're heard.
#[derive(Resource, Default)]
struct Heard(Vec<(String, nos_engine::sound::SoundPlace)>);

/// Its sound is heard from it as it sets off, once each way (a file of its folder each
/// time), and not while it stands still.
#[test]
fn a_swings_sound_starts_as_it_sets_off() {
    use nos_engine::sound::{SoundPlace, Voice};
    let mut app = editor_app();
    app.init_resource::<Heard>().add_observer(|added: Trigger<OnAdd, Voice>, voices: Query<&Voice>, mut heard: ResMut<Heard>| {
        let voice = voices.get(added.target()).unwrap();
        heard.0.push((voice.source().sound.clone(), voice.place()));
    });
    let mut level = door_level();
    let door = level.objects.iter_mut().find(|object| object.name == "Door").unwrap();
    door.game_components.insert("Swing".into(), "(angle: 90.0, speed: 180.0, sound: \"Sounds/Doors/Open\")".into());
    app.world_mut().send_event(LevelCommand::Replace(level));
    app.update();
    let (door, swing, _) = swing_of(&mut app);
    assert_eq!(swing.sound, "Sounds/Doors/Open", "read from the level");
    app.world_mut().resource_mut::<NextState<EngineMode>>().set(EngineMode::Playing);
    app.update();
    until_loaded(&mut app);
    run(&mut app, 0.25);
    assert!(app.world().resource::<Heard>().0.is_empty(), "shut and staying shut");
    app.world_mut().get_mut::<Swing>(door).unwrap().open = true;
    run(&mut app, 1.0);
    app.world_mut().get_mut::<Swing>(door).unwrap().open = false;
    run(&mut app, 1.0);
    let heard = &app.world().resource::<Heard>().0;
    assert_eq!(heard.len(), 2, "{heard:?}");
    assert!(heard.iter().all(|(sound, place)| sound == "Sounds/Doors/Open" && *place == SoundPlace::On(door)), "{heard:?}");
}

/// Each creak is heard from it as it passes its angle, opening and again shutting, read
/// from the level's list; its files found by Where It's Used.
#[test]
fn a_swings_creaks_are_heard_as_it_passes_their_angles() {
    use nos_engine::sound::Voice;
    let mut app = editor_app();
    app.init_resource::<Heard>().add_observer(|added: Trigger<OnAdd, Voice>, voices: Query<&Voice>, mut heard: ResMut<Heard>| {
        let voice = voices.get(added.target()).unwrap();
        heard.0.push((voice.source().sound.clone(), voice.place()));
    });
    let mut level = door_level();
    let door = level.objects.iter_mut().find(|object| object.name == "Door").unwrap();
    let creaks = r#"creaks: [(at: 30.0, sound: "Sounds/Creaks/creak_1.wav"), (at: 80.0, sound: "Sounds/Creaks/creaky_hinge.wav"), (at: 120.0, sound: "Sounds/Creaks/creak_2.wav")]"#;
    door.game_components.insert("Swing".into(), format!("(angle: 90.0, speed: 180.0, {creaks})"));
    app.world_mut().send_event(LevelCommand::Replace(level));
    app.update();
    let (door, mut swing, _) = swing_of(&mut app);
    assert_eq!(swing.creaks[1], SwingCreak { at: 80.0, sound: "Sounds/Creaks/creaky_hinge.wav".into() }, "read from the level");
    let mut files = Vec::new();
    nos_engine::game_state::for_each_asset_path(&mut swing, |_, at, path| files.push(format!("{at} {path}")));
    assert_eq!(files[1..], ["creaks.sound Sounds/Creaks/creak_1.wav", "creaks.sound Sounds/Creaks/creaky_hinge.wav", "creaks.sound Sounds/Creaks/creak_2.wav"], "{files:?}");

    app.world_mut().resource_mut::<NextState<EngineMode>>().set(EngineMode::Playing);
    app.update();
    until_loaded(&mut app);
    app.world_mut().get_mut::<Swing>(door).unwrap().open = true;
    run(&mut app, 1.0);
    let sounds = |app: &App| app.world().resource::<Heard>().0.iter().map(|(sound, _)| sound.clone()).collect::<Vec<_>>();
    assert_eq!(sounds(&app), ["Sounds/Creaks/creak_1.wav", "Sounds/Creaks/creaky_hinge.wav"], "opening, not past 90");
    app.world_mut().get_mut::<Swing>(door).unwrap().open = false;
    run(&mut app, 1.0);
    assert_eq!(sounds(&app)[2..], ["Sounds/Creaks/creaky_hinge.wav", "Sounds/Creaks/creak_1.wav"], "shutting");
}

/// A double door: each half's partner is the other, named in the level by its name
/// (the first naming one written after it), found as the level opens and saved by name
/// again; opening one opens both, shutting the other shuts both.
#[test]
fn a_swings_partner_opens_and_shuts_with_it() {
    let mut app = editor_app();
    let mut level = Level::empty("Double Door");
    for (name, partner, x) in [("Left Door", "Right Door", 0.0), ("Right Door", "Left Door", 1.0)] {
        let mut half = LevelObjectData::new(name, Transform::from_xyz(x, 1.0, 0.0), ObjectKind::Empty);
        half.game_components.insert("Swing".into(), format!("(angle: 90.0, speed: 180.0, partner: Some(\"{partner}\"))"));
        level.objects.push(half);
    }
    app.world_mut().send_event(LevelCommand::Replace(level));
    app.update();
    let named = |app: &mut App, name: &str| {
        let mut objects = app.world_mut().query::<(Entity, &Name)>();
        objects.iter(app.world()).find(|(_, own)| own.as_str() == name).map(|(object, _)| object).unwrap()
    };
    let (left, right) = (named(&mut app, "Left Door"), named(&mut app, "Right Door"));
    assert_eq!(app.world().get::<Swing>(left).unwrap().partner, Some(right), "found as the level opens");
    assert_eq!(app.world().get::<Swing>(right).unwrap().partner, Some(left));
    let saved = nos_engine::level::collect_level(app.world_mut(), "Double Door");
    let saved = &saved.objects.iter().find(|object| object.name == "Left Door").unwrap().game_components["Swing"];
    assert!(saved.contains("partner:Some(\"Right Door\")"), "{saved}");

    app.world_mut().resource_mut::<NextState<EngineMode>>().set(EngineMode::Playing);
    app.update();
    until_loaded(&mut app);
    app.world_mut().get_mut::<Swing>(left).unwrap().open = true;
    run(&mut app, 1.0);
    assert!(app.world().get::<Swing>(left).unwrap().is_fully_open() && app.world().get::<Swing>(right).unwrap().is_fully_open(), "both open");
    app.world_mut().get_mut::<Swing>(right).unwrap().open = false;
    run(&mut app, 1.0);
    let opened = |app: &App, half: Entity| app.world().get::<Swing>(half).unwrap().opened;
    assert_eq!((opened(&app, left), opened(&app, right)), (0.0, 0.0), "both shut");
}

/// A locked door: its Lock, with its key's Item file, read from the level; while it's
/// locked, opening its Swing does nothing, once unlocked it opens. Its key's file is
/// found by Where It's Used as a data asset's, and followed when it's moved; Stop puts
/// the lock back as play found it.
#[test]
fn a_lock_holds_its_swing_shut_until_unlocked() {
    use nos_engine::game_state::{for_each_asset_path, read_game_component, AssetKind};
    let mut app = editor_app();
    let mut level = door_level();
    let door = level.objects.iter_mut().find(|object| object.name == "Door").unwrap();
    door.game_components.insert("Lock".into(), "(key: \"Items/Bedroom Key.data.ron\")".into());
    app.world_mut().send_event(LevelCommand::Replace(level));
    app.update();
    let (door, _, _) = swing_of(&mut app);
    assert_eq!(app.world().get::<Lock>(door), Some(&Lock { locked: true, key: "Items/Bedroom Key.data.ron".into() }), "read from the level");

    app.world_mut().resource_mut::<NextState<EngineMode>>().set(EngineMode::Playing);
    app.update();
    until_loaded(&mut app);
    app.world_mut().get_mut::<Swing>(door).unwrap().open = true;
    run(&mut app, 1.0);
    let (_, swing, _) = swing_of(&mut app);
    assert_eq!((swing.open, swing.opened), (false, 0.0), "held shut");
    app.world_mut().get_mut::<Lock>(door).unwrap().locked = false;
    app.world_mut().get_mut::<Swing>(door).unwrap().open = true;
    run(&mut app, 1.0);
    assert!(swing_of(&mut app).1.is_fully_open(), "unlocked, it opens");
    stop(&mut app);
    assert!(app.world().get::<Lock>(door).unwrap().locked, "locked again after Stop");

    let saved = nos_engine::level::collect_level(app.world_mut(), "Swing");
    let text = &saved.objects.iter().find(|object| object.name == "Door").unwrap().game_components["Lock"];
    let mut lock = read_game_component("Lock", text).unwrap();
    let mut found = Vec::new();
    for_each_asset_path(lock.as_partial_reflect_mut(), |kind, at, path| {
        found.push((kind, at.to_owned(), path.clone()));
        *path = "Items/Keys/Bedroom Key.data.ron".into();
    });
    assert_eq!(found, [(AssetKind::Data, "key".to_owned(), "Items/Bedroom Key.data.ron".to_owned())]);
    assert_eq!(lock.downcast_ref::<Lock>().unwrap().key, "Items/Keys/Bedroom Key.data.ron", "followed when moved");
}

/// A double door with one half locked: opening the unlocked half opens it alone, the
/// locked half staying shut all the while (not opened for a frame), and shutting it
/// again leaves the locked half as it was.
#[test]
fn the_unlocked_half_of_a_double_door_opens_alone() {
    let mut app = editor_app();
    let mut level = Level::empty("Double Door");
    for (name, partner, x) in [("Left Door", "Right Door", 0.0), ("Right Door", "Left Door", 1.0)] {
        let mut half = LevelObjectData::new(name, Transform::from_xyz(x, 1.0, 0.0), ObjectKind::Empty);
        half.game_components.insert("Swing".into(), format!("(angle: 90.0, speed: 180.0, partner: Some(\"{partner}\"))"));
        level.objects.push(half);
    }
    let locked = level.objects.iter_mut().find(|object| object.name == "Right Door").unwrap();
    locked.game_components.insert("Lock".into(), "(locked: true)".into());
    app.world_mut().send_event(LevelCommand::Replace(level));
    app.update();
    let named = |app: &mut App, name: &str| {
        let mut objects = app.world_mut().query::<(Entity, &Name)>();
        objects.iter(app.world()).find(|(_, own)| own.as_str() == name).map(|(object, _)| object).unwrap()
    };
    let (left, right) = (named(&mut app, "Left Door"), named(&mut app, "Right Door"));
    let shut = *app.world().get::<Transform>(right).unwrap();
    app.world_mut().resource_mut::<NextState<EngineMode>>().set(EngineMode::Playing);
    app.update();
    until_loaded(&mut app);
    app.world_mut().get_mut::<Swing>(left).unwrap().open = true;
    for _ in 0..60 {
        app.update();
        let locked = app.world().get::<Swing>(right).unwrap();
        assert!(!locked.open && locked.opened == 0.0, "the locked half never opens: {locked:?}");
        assert_eq!(*app.world().get::<Transform>(right).unwrap(), shut);
        assert!(app.world().get::<Swing>(left).unwrap().open, "the unlocked half isn't shut by it");
    }
    assert!(app.world().get::<Swing>(left).unwrap().is_fully_open(), "opened alone");
    app.world_mut().get_mut::<Swing>(left).unwrap().open = false;
    run(&mut app, 1.0);
    assert_eq!(app.world().get::<Swing>(left).unwrap().opened, 0.0, "shut again");
    assert_eq!(app.world().get::<Swing>(right).unwrap().opened, 0.0);
}

/// Lock's key takes only the game's Item files, and Swing's partner only objects with a
/// Swing: said in their code, as Properties' pickers choose them.
#[test]
fn a_locks_key_is_an_item_and_a_swings_partner_a_swing() {
    use bevy::reflect::{TypeInfo, Typed};
    use nos_engine::prelude::{DataOf, OnlyWith};
    let attributes = |info: &'static TypeInfo, name: &str| {
        let TypeInfo::Struct(info) = info else { panic!("a struct") };
        info.field(name).unwrap().custom_attributes()
    };
    assert_eq!(attributes(Lock::type_info(), "key").get::<DataOf>(), Some(&DataOf("Item")));
    assert_eq!(attributes(Swing::type_info(), "partner").get::<OnlyWith>(), Some(&OnlyWith("Swing")));
}

/// What Properties says of Swing's fields comes from its code: the `///` comments as
/// tooltips, the units, limits and name shown from its `#[reflect(@...)]` attributes.
#[test]
fn swings_fields_say_their_units_limits_and_tooltips() {
    use bevy::reflect::{TypeInfo, Typed};
    use nos_engine::{game_state::field_info, prelude::Unit};
    let TypeInfo::Struct(info) = Swing::type_info() else { panic!("a struct") };
    let of = |name: &str| {
        let field = info.field(name).unwrap();
        field_info(field.custom_attributes(), field.docs())
    };
    let angle = of("angle");
    assert_eq!((angle.units, angle.clamp_min, angle.clamp_max), (Some(Unit::Degrees), Some(-180.0), Some(180.0)));
    assert_eq!(angle.tooltip, "How far it opens; less than 0 the other way.");
    assert_eq!((of("speed").units, of("speed").clamp_min), (Some(Unit::DegreesPerSecond), Some(0.0)));
    assert_eq!((of("hinge").units, of("hinge").display_name.as_str()), (Some(Unit::Metres), "Hinge Offset"));
    assert_eq!(of("sound").asset, Some(nos_engine::prelude::AssetKind::Sound), "a sound's file, chosen from the game's");
}
