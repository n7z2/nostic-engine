//! EventZone's conditions and what it sets as it fires, the game's flags and counts
//! (engine: `game`), and SaveSlot keeping them in a save (engine: `saves`), in a
//! temporary folder of the test's own, never a player's.

use std::path::{Path, PathBuf};

use super::items::{items_app, look, play, take, thing, KEY, TAPE};
use super::*;
use nos_engine::saves::{GameValues, SaveFolder};

fn values(app: &App) -> GameValues {
    app.world().resource::<GameValues>().clone()
}

fn set_flag(app: &mut App, name: &str) {
    app.world_mut().resource_mut::<GameValues>().set_flag(name, true);
}

fn set_count(app: &mut App, name: &str, value: i32) {
    app.world_mut().resource_mut::<GameValues>().set_count(name, value);
}

/// An EventZone round the origin that shows "Fired." when it fires, with `fields`.
fn zone(fields: &[(&str, &str)]) -> LevelObjectData {
    let shown = [("text", r#""Fired.""#), ("text_seconds", "0.3")];
    LevelObjectData::new("Zone", Transform::from_xyz(0.0, 1.0, 0.0), ObjectKind::Empty)
        .with_actor(actor("EventZone", &[&shown[..], fields].concat()))
        .with_volume(zone_volume())
}

/// A zone `x` metres to the side that tells `object` `event` each time the player is in it.
fn teller(object: &str, event: &str, x: f32) -> LevelObjectData {
    let tell = format!(r#"[{{"object": "{object}", "event": "{event}"}}]"#);
    LevelObjectData::new(format!("Tell {event}"), Transform::from_xyz(x, 1.0, 0.0), ObjectKind::Empty)
        .with_actor(actor("EventZone", &[("tell", &tell), ("once", "false")]))
        .with_volume(zone_volume())
}

fn fired(app: &mut App) -> bool {
    text_of(app, "Zone Text") == "Fired."
}

fn put_player(app: &mut App, at: Vec3) {
    let player = object_named(app, "Player");
    app.world_mut().get_mut::<Transform>(player).unwrap().translation = at;
}

/// The player goes to `x`, stays a moment, and comes back to the origin.
fn visit(app: &mut App, x: f32) {
    put_player(app, Vec3::X * x);
    run(app, 0.3);
    put_player(app, Vec3::ZERO);
    run(app, 0.1);
}

#[test]
fn a_zone_waits_for_its_flags_and_counts_and_sets_its_own() {
    let fields = [
        ("needs_flag", r#""door open""#),
        ("needs_count", r#""fuses""#),
        ("needs_count_at_least", "2"),
        ("set_flag", r#""zone fired""#),
        ("add_to_count", r#""fired""#),
        ("add_to_count_by", "2"),
    ];
    let mut app = app(&[floor(), player(Vec3::ZERO), zone(&fields)]);
    assert!(!fired(&mut app), "no flag yet");
    set_flag(&mut app, "door open");
    run(&mut app, 0.1);
    assert!(!fired(&mut app), "the count's too low");
    set_count(&mut app, "fuses", 1);
    run(&mut app, 0.1);
    assert!(!fired(&mut app));
    // Met while the player stays inside: it fires then.
    set_count(&mut app, "fuses", 2);
    run(&mut app, 0.1);
    assert!(fired(&mut app));
    assert!(values(&app).flag("zone fired"));
    assert_eq!(values(&app).count("fired"), 2);
    run(&mut app, 0.4);
    visit(&mut app, 10.0);
    assert!(!fired(&mut app), "once");
    assert_eq!(values(&app).count("fired"), 2);

    // Met while the player is outside: not until they walk in again.
    let mut app = super::app(&[floor(), player(Vec3::X * 10.0), zone(&[("needs_flag", r#""door open""#)])]);
    put_player(&mut app, Vec3::ZERO);
    run(&mut app, 0.2);
    put_player(&mut app, Vec3::X * 10.0);
    run(&mut app, 0.1);
    set_flag(&mut app, "door open");
    run(&mut app, 0.2);
    assert!(!fired(&mut app), "nobody inside");
    put_player(&mut app, Vec3::ZERO);
    run(&mut app, 0.1);
    assert!(fired(&mut app));

    // Not once its unless_flag is set: a zone set to fire once in all, saves too.
    let fields = [("unless_flag", r#""seen""#), ("set_flag", r#""seen""#), ("once", "false")];
    let mut app = super::app(&[floor(), player(Vec3::ZERO), zone(&fields)]);
    assert!(fired(&mut app), "the first time");
    run(&mut app, 0.4);
    visit(&mut app, 10.0);
    assert!(!fired(&mut app), "its own flag set");
}

/// enable and disable, as Unreal's Gate opens and closes.
#[test]
fn a_zone_is_enabled_and_disabled_by_events() {
    let objects = [
        floor(),
        player(Vec3::ZERO),
        zone(&[("enabled", "false"), ("once", "false")]),
        teller("Zone", "enable", 10.0),
        teller("Zone", "disable", -10.0),
    ];
    let mut app = app(&objects);
    run(&mut app, 0.3);
    assert!(!fired(&mut app), "starts closed");
    visit(&mut app, 10.0);
    assert!(fired(&mut app), "enabled, then walked into");
    run(&mut app, 0.4);
    visit(&mut app, -10.0);
    assert!(!fired(&mut app), "disabled again");
    stop(&mut app);
    let class = &app.world().resource::<ActorRegistry>().0["EventZone"];
    let names: Vec<&str> = class.events.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, ["enable", "disable"], "listed for Tell's dropdown");
}

#[test]
fn a_zone_waits_for_an_item_in_the_inventory() {
    let mut app = play(&[thing("Key", KEY, 0), zone(&[("needs_item", &format!("\"{KEY}\""))])]);
    run(&mut app, 0.3);
    assert!(!fired(&mut app), "not without the key");
    take(&mut app);
    run(&mut app, 0.1);
    assert!(fired(&mut app), "taken while inside");
}

/// A box in front of the player (who looks along -Z), 4 m away.
fn vase() -> LevelObjectData {
    let mut vase = solid(Shape::Cuboid { size: [0.4, 0.6, 0.4] }, Transform::from_xyz(0.0, 1.5, -4.0));
    vase.name = "Vase".into();
    vase
}

#[test]
fn a_zone_waits_until_its_thing_isnt_seen() {
    let unseen = ("unless_seen", r#""Vase""#);
    let mut app = app(&[floor(), player(Vec3::ZERO), vase(), zone(&[unseen])]);
    run(&mut app, 0.5);
    assert!(!fired(&mut app), "looked at");
    turn(&mut app, std::f32::consts::PI);
    run(&mut app, 0.4);
    assert!(fired(&mut app), "the player turned away");

    // In front, behind a wall.
    let wall = solid(Shape::Cuboid { size: [3.0, 3.0, 0.2] }, Transform::from_xyz(0.0, 1.5, -2.0));
    let mut app = super::app(&[floor(), wall, player(Vec3::ZERO), vase(), zone(&[unseen])]);
    assert!(fired(&mut app), "not seen through a wall");

    // Seen again during its delay: it waits until it isn't.
    let mut app = super::app(&[floor(), player(Vec3::ZERO), vase(), zone(&[unseen, ("delay", "0.5")])]);
    turn(&mut app, std::f32::consts::PI);
    run(&mut app, 0.3);
    turn(&mut app, 0.0);
    run(&mut app, 0.8);
    assert!(!fired(&mut app), "seen as its delay ended");
    turn(&mut app, std::f32::consts::PI);
    run(&mut app, 0.4);
    assert!(fired(&mut app));
}

/// A Pickup's flag is set as Hands picks it up or the Inventory takes it.
#[test]
fn a_pickup_sets_its_flag_when_taken() {
    let flagged = |mut thing: LevelObjectData, flag: &str| {
        thing.actor.as_mut().unwrap().set("taken_flag", &format!("\"{flag}\"")).unwrap();
        thing
    };
    let mut app = play(&[flagged(thing("Tape", TAPE, 0), "tape taken")]);
    assert!(!values(&app).flag("tape taken"));
    tap(&mut app, KeyCode::KeyE);
    run(&mut app, 0.1);
    assert!(values(&app).flag("tape taken"), "in the hands");

    let mut app = play(&[flagged(thing("Key", KEY, 0), "key taken")]);
    tap(&mut app, KeyCode::KeyE);
    assert!(!values(&app).flag("key taken"), "only looked at yet");
    tap(&mut app, KeyCode::KeyE);
    run(&mut app, 0.1);
    assert!(values(&app).flag("key taken"), "kept");
    stop(&mut app);
    assert_eq!(values(&app), GameValues::default(), "none after Stop");
}

fn temp_folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nos_apartment_saves_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

/// Play again after Stop.
fn play_again(app: &mut App, seconds: f32) {
    app.world_mut().resource_mut::<NextState<nos_engine::EngineMode>>().set(nos_engine::EngineMode::Playing);
    run(app, seconds);
}

#[test]
fn a_save_slot_keeps_the_flags_for_the_next_play() {
    let folder = temp_folder("slot");
    let found = zone(&[
        ("unless_flag", r#""found""#),
        ("set_flag", r#""found""#),
        ("add_to_count", r#""finds""#),
        ("tell", r#"[{"object": "Save Slot", "event": "save"}]"#),
    ]);
    let slot = LevelObjectData::new("Save Slot", Transform::IDENTITY, ObjectKind::Empty)
        .with_actor(actor("SaveSlot", &[("slot", r#""Test Slot""#), ("load_on_start", "true")]));
    let objects = [floor(), player(Vec3::ZERO), found, slot, teller("Save Slot", "remove", 10.0)];
    let mut app = game_app(GamePlugin);
    app.insert_resource(SaveFolder(Some(folder.clone())));
    app.world_mut().spawn(player_camera());
    for object in &objects {
        spawn_object(app.world_mut(), object);
    }
    run(&mut app, 0.3);
    assert!(fired(&mut app));
    let file = folder.join("Test Slot.sav");
    assert!(file.is_file(), "told to save");
    assert_eq!(values(&app).count("finds"), 1);

    stop(&mut app);
    play_again(&mut app, 0.3);
    assert!(values(&app).flag("found"), "loaded as play started");
    assert!(!fired(&mut app), "so the zone doesn't fire again");
    assert_eq!(values(&app).count("finds"), 1);

    visit(&mut app, 10.0);
    assert!(!file.exists(), "removed");
    stop(&mut app);
    play_again(&mut app, 0.3);
    assert!(fired(&mut app), "no save: a new game");
    let _ = std::fs::remove_dir_all(&folder);
}

/// The Apartment as saved (without its intro), with the player at `at` turned by `yaw` and saves in
/// `folder`. The models can't be read here: the tape and the key are boxes of their size,
/// where they lie.
fn the_apartment(at: Vec3, yaw: f32, folder: &Path) -> App {
    the_apartment_with(at, yaw, folder, |_| {})
}

/// The Apartment as [`the_apartment`], each object changed by `change` first.
fn the_apartment_with(at: Vec3, yaw: f32, folder: &Path, mut change: impl FnMut(&mut LevelObjectData)) -> App {
    let mut level = Level::load(&level_path("Apartment")).unwrap();
    without_intro(&mut level);
    for object in &mut level.objects {
        change(object);
        match object.name.as_str() {
            "Player" => object.transform = (&Transform::from_translation(at).with_rotation(Quat::from_rotation_y(yaw))).into(),
            "Tape" => object.kind = solid(Shape::Cuboid { size: [0.19, 0.1, 0.025] }, Transform::IDENTITY).kind,
            "Bedroom Key" => object.kind = solid(Shape::Cuboid { size: [0.16, 0.035, 0.005] }, Transform::IDENTITY).kind,
            _ => {}
        }
    }
    let mut app = items_app();
    app.insert_resource(SaveFolder(Some(folder.to_path_buf())));
    app.init_resource::<nos_engine::bake::BakeCountdown>().init_resource::<CurrentLevel>();
    replace_level(app.world_mut(), &level);
    until_loaded(&mut app);
    run(&mut app, 1.0);
    app
}

fn ceiling_light_on(app: &mut App) -> bool {
    let light = object_named(app, "Ceiling Tube Light");
    app.world().get::<LightHidden>(light).is_none()
}

/// The kitchen's scare: not before the tape is picked up, and not while the player
/// looks at its ceiling tube.
#[test]
fn the_apartments_kitchen_waits_for_the_tape_and_an_unwatched_lamp() {
    let folder = temp_folder("kitchen");
    let in_the_kitchen = Vec3::new(-2.0, 0.0, -3.0);
    let mut app = the_apartment(in_the_kitchen, 0.0, &folder);
    run(&mut app, 1.5);
    assert!(ceiling_light_on(&mut app), "not before the tape");

    // The tape, from the coffee table.
    let eyes = Vec3::new(-1.05, 1.6, 2.6);
    put_player(&mut app, eyes.with_y(0.0));
    let to_tape = position(&mut app, "Tape") - eyes;
    look(&mut app, (to_tape.y / Vec2::new(to_tape.x, to_tape.z).length()).atan(), 0.0);
    assert_eq!(prompt(&mut app), "[E] Pick up Video Tape");
    tap(&mut app, KeyCode::KeyE);
    run(&mut app, 0.1);
    assert!(values(&app).flag("tape taken"));

    // Into the kitchen looking up at the tube: it waits.
    put_player(&mut app, Vec3::new(-2.0, 0.0, -2.0));
    look(&mut app, 1.2, std::f32::consts::PI);
    run(&mut app, 0.2);
    put_player(&mut app, in_the_kitchen);
    run(&mut app, 2.0);
    assert!(ceiling_light_on(&mut app), "looked at");
    look(&mut app, 0.0, std::f32::consts::PI);
    run(&mut app, 1.5);
    assert!(!ceiling_light_on(&mut app), "off once the player looked away");
    assert_eq!(text_of(&mut app, "Zone Text"), "Something moved behind you.");
    let _ = std::fs::remove_dir_all(&folder);
}

/// Three cold spots counted unlock the bedroom; the count is saved, and kept the next time.
#[test]
fn the_apartments_cold_spots_unlock_the_bedroom_and_are_saved() {
    let folder = temp_folder("cold_spots");
    let mut app = the_apartment(Vec3::new(-3.2, 0.0, 4.1), 0.0, &folder);
    let spots = [Vec3::new(-4.55, 0.0, 3.0), Vec3::new(-4.4, 0.0, -3.8), Vec3::new(0.3, 0.0, 0.3)];
    for (nth, spot) in spots.iter().enumerate() {
        put_player(&mut app, *spot);
        run(&mut app, 0.3);
        assert_eq!(text_of(&mut app, "Zone Text"), "It's cold here.", "spot {}", nth + 1);
        assert_eq!(values(&app).count("cold spots"), nth as i32 + 1);
        put_player(&mut app, Vec3::new(-2.0, 0.0, 1.0));
        run(&mut app, 0.3);
    }
    run(&mut app, 1.2);
    assert_eq!(text_of(&mut app, "Zone Text"), "Somewhere a lock clicked.");
    let saved = folder.join("Apartment.sav");
    assert!(saved.is_file(), "each spot saved");

    let at_the_door = Vec3::new(-0.5, 0.0, 4.0);
    let opens = |app: &mut App| {
        put_player(app, at_the_door);
        look(app, 0.0, -std::f32::consts::FRAC_PI_2);
        let shut = position(app, "Bedroom Door");
        tap(app, KeyCode::KeyE);
        run(app, 1.0);
        position(app, "Bedroom Door").distance(shut) > 0.4
    };
    assert!(opens(&mut app), "unlocked");

    // The Apartment itself doesn't load it as play starts: a save of flags alone
    // would have the tape taken while it lies on the table.
    stop(&mut app);
    assert_eq!(values(&app), GameValues::default());
    play_again(&mut app, 2.0);
    assert_eq!(values(&app).count("cold spots"), 0, "not loaded");
    assert!(saved.is_file(), "and kept");
    drop(app);

    // With its Save Slot loading on start: the count loaded, the door unlocked
    // again, the spots not counted twice.
    let mut app = the_apartment_with(Vec3::new(-3.2, 0.0, 4.1), 0.0, &folder, |object| {
        if object.name == "Save Slot" {
            object.actor = Some(actor("SaveSlot", &[("slot", r#""Apartment""#), ("load_on_start", "true")]));
        }
    });
    assert_eq!(values(&app).count("cold spots"), 3);
    put_player(&mut app, spots[0]);
    run(&mut app, 0.3);
    assert_eq!(values(&app).count("cold spots"), 3, "found before");
    assert!(opens(&mut app), "unlocked from the saved count");

    // No save: locked.
    stop(&mut app);
    std::fs::remove_file(&saved).unwrap();
    play_again(&mut app, 2.0);
    assert!(!opens(&mut app), "locked without the spots");
    let _ = std::fs::remove_dir_all(&folder);
}

/// At the bedroom door a line only once the key is kept.
#[test]
fn the_apartments_bedroom_door_says_something_only_with_the_key() {
    let folder = temp_folder("key");
    let at_the_door = Vec3::new(0.5, 0.0, 4.0);
    let mut app = the_apartment(at_the_door, 0.0, &folder);
    run(&mut app, 0.5);
    assert_eq!(text_of(&mut app, "Zone Text"), "", "not without the key");

    let eyes = Vec3::new(-2.75, 1.6, -3.6);
    put_player(&mut app, eyes.with_y(0.0));
    let to_key = position(&mut app, "Bedroom Key") - eyes;
    look(&mut app, (to_key.y / Vec2::new(to_key.x, to_key.z).length()).atan(), 0.0);
    take(&mut app);
    put_player(&mut app, at_the_door);
    run(&mut app, 0.3);
    assert_eq!(text_of(&mut app, "Zone Text"), "The key is cold in your pocket.");
    let _ = std::fs::remove_dir_all(&folder);
}
