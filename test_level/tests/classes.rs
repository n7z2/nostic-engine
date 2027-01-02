//! Plays small levels without a window to check the game's classes.

use bevy::{input::ButtonState, prelude::*};
use apartment_tests::{asset_root, level_path, project_file, test_app_with, GamePlugin};
use nos_engine::{
    import::{reimport::points_changed, ModelPoint},
    level::{collect_level, replace_level},
    prelude::*,
    project::ProjectSettings,
    testing::{check_sounds, floor, key, player_camera, run, solid, stop, until_loaded},
};

mod clips;
mod conditions;
mod cutscene;
mod items;
mod menus;

/// A test app with the Apartment's classes and its project settings (its keys:
/// Project Settings > Input in `project.ron`), as the game starts.
fn game_app<M>(plugins: impl bevy::app::Plugins<M>) -> App {
    let mut app = test_app_with(60.0, plugins);
    app.insert_resource(ProjectSettings::load(&project_file()));
    app
}

fn app(objects: &[LevelObjectData]) -> App {
    let mut app = game_app(GamePlugin);
    app.world_mut().spawn(player_camera());
    for object in objects {
        spawn_object(app.world_mut(), object);
    }
    run(&mut app, 0.3);
    app
}

/// The Apartment's level without its intro (the object "Intro", tests/cutscene.rs),
/// which would take the player's controls for its first seconds.
fn without_intro(level: &mut Level) {
    level.objects.retain(|o| o.name != "Intro");
}

/// The player, with the Apartment's PlayerCharacter class that walks it with
/// the movement keys.
fn player(at: Vec3) -> LevelObjectData {
    LevelObjectData::new("Player", Transform::from_translation(at), ObjectKind::Player)
        .with_actor(actor("PlayerCharacter", &[]))
}

/// The Hands class that does what E does, on an object of its own as the Apartment's
/// HUD class is made.
fn hands() -> LevelObjectData {
    LevelObjectData::new("Hands", Transform::IDENTITY, ObjectKind::Empty).with_actor(actor("Hands", &[]))
}

/// What the Hands widget says E does: "[E] Open", or "".
fn prompt(app: &mut App) -> String {
    use nos_engine::widget::{ElementKind, WidgetElement};
    let mut query = app.world_mut().query::<&WidgetElement>();
    let prompt = query.iter(app.world()).find(|e| e.0.name == "Prompt").expect("Hands makes its widget");
    match &prompt.0.kind {
        ElementKind::Text(look) => look.text.clone(),
        other => panic!("the prompt is text, not {other:?}"),
    }
}

fn actor(class: &str, fields: &[(&str, &str)]) -> ActorData {
    let mut actor = ActorData::new(class);
    for (name, value) in fields {
        actor.set(name, value).unwrap();
    }
    actor
}

/// A door across the way, 2 m in front of the origin, tagged Door as Hands wants.
fn door(fields: &[(&str, &str)]) -> LevelObjectData {
    let shape = Shape::Cuboid { size: [1.0, 2.2, 0.1] };
    let mut door = solid(shape, Transform::from_xyz(0.0, 1.1, -2.0));
    door.name = "Door".into();
    door.tags = vec!["Door".into()];
    door.with_actor(actor("Door", fields))
}

fn position(app: &mut App, name: &str) -> Vec3 {
    let mut query = app.world_mut().query_filtered::<(&Name, &Transform), With<LevelObject>>();
    let found = query.iter(app.world()).find(|(n, _)| n.as_str() == name);
    found.unwrap().1.translation
}

/// Its own transform (from its parent, if attached), whatever kind of object it is.
fn transform_of(app: &mut App, name: &str) -> Transform {
    let mut query = app.world_mut().query::<(&Name, &Transform)>();
    *query.iter(app.world()).find(|(n, _)| n.as_str() == name).unwrap_or_else(|| panic!("no {name}")).1
}

/// Where it is in the world, also when it's attached to something.
fn world_position(app: &mut App, name: &str) -> Vec3 {
    let mut query = app.world_mut().query_filtered::<(&Name, &GlobalTransform), With<LevelObject>>();
    let found = query.iter(app.world()).find(|(n, _)| n.as_str() == name);
    found.unwrap().1.translation()
}

fn tap(app: &mut App, code: KeyCode) {
    key(app, code, ButtonState::Pressed);
    run(app, 0.05);
    key(app, code, ButtonState::Released);
    run(app, 0.05);
}

fn walk(app: &mut App, seconds: f32) {
    key(app, KeyCode::KeyW, ButtonState::Pressed);
    run(app, seconds);
    key(app, KeyCode::KeyW, ButtonState::Released);
    run(app, 0.05);
}

#[test]
fn door_blocks_until_used() {
    let mut app = app(&[floor(), player(Vec3::ZERO), hands(), door(&[])]);
    walk(&mut app, 1.0);
    let z = position(&mut app, "Player").z;
    assert!((z + 1.55).abs() < 0.05, "stopped by the closed door: {z}");

    tap(&mut app, KeyCode::KeyE);
    run(&mut app, 1.0);
    let open = position(&mut app, "Door");
    assert!((open.x - 0.54).abs() < 0.05 && (open.z + 2.5).abs() < 0.05, "{open}");

    stop(&mut app);
    assert_eq!(position(&mut app, "Door"), Vec3::new(0.0, 1.1, -2.0));
}

#[test]
fn says_what_e_does() {
    let mut app = app(&[floor(), player(Vec3::Z * 2.0), hands(), door(&[])]);
    run(&mut app, 0.2);
    assert_eq!(prompt(&mut app), "", "too far away");
    walk(&mut app, 1.5);
    assert_eq!(prompt(&mut app), "[E] Open");
    tap(&mut app, KeyCode::KeyE);
    assert_eq!(prompt(&mut app), "[E] Close", "the door tags itself Open");
}

#[test]
fn says_what_e_does_in_third_person_too() {
    // The view is 4.5 m behind the player, but the reach counts from the player.
    let mut app = app(&[floor(), player(Vec3::ZERO), hands(), door(&[])]);
    assert_eq!(prompt(&mut app), "[E] Open");
    tap(&mut app, KeyCode::KeyV);
    let mut query = app.world_mut().query::<&PlayerController>();
    assert_eq!(query.single(app.world()).unwrap().arm_length, 4.5, "V is third person");
    run(&mut app, 0.2);
    assert_eq!(prompt(&mut app), "[E] Open");
}

/// A thing tagged Pickup at eye height, 1.5 m in front of the origin.
fn pickup() -> LevelObjectData {
    let mut tape = solid(Shape::Cuboid { size: [0.2, 0.1, 0.1] }, Transform::from_xyz(0.0, 1.6, -1.5));
    tape.name = "Tape".into();
    tape.tags = vec!["Pickup".into(), "Item.Tape".into()];
    tape
}

#[test]
fn things_tagged_pickup_are_carried_in_front_of_the_view() {
    let mut hands = hands();
    hands.actor = Some(actor("Hands", &[("put_down_sound", "\"Sounds/Doors/door_locked.wav\"")]));
    let mut app = app(&[floor(), player(Vec3::ZERO), hands, pickup()]);
    let player = {
        let mut query = app.world_mut().query_filtered::<Entity, With<PlayerController>>();
        query.single(app.world()).unwrap()
    };
    let eyes = |app: &mut App| {
        let height = app.world().get::<Character>(player).unwrap().eye_height;
        position(app, "Player") + Vec3::Y * height
    };
    let look_down = |app: &mut App, pitch: f32| app.world_mut().get_mut::<Pawn>(player).unwrap().pitch = pitch;
    // Straight ahead at the tape, whatever the eye height.
    let tape_height = position(&mut app, "Tape").y;
    let pitch = ((tape_height - eyes(&mut app).y) / 1.5).atan();
    look_down(&mut app, pitch);
    run(&mut app, 0.1);
    assert_eq!(prompt(&mut app), "[E] Pick up");

    tap(&mut app, KeyCode::KeyE);
    look_down(&mut app, 0.0);
    run(&mut app, 0.1);
    let in_front = eyes(&mut app) + Vec3::new(0.0, -0.2, -0.55);
    let held = world_position(&mut app, "Tape");
    assert!(held.distance(in_front) < 0.05, "held: {held}");
    assert_eq!(prompt(&mut app), "", "nothing facing up to put it on");

    walk(&mut app, 0.5);
    let player_z = position(&mut app, "Player").z;
    assert!(player_z < -0.5, "walked forward, not stopped by the tape: {player_z}");
    let in_front = eyes(&mut app) + Vec3::new(0.0, -0.2, -0.55);
    assert!(world_position(&mut app, "Tape").distance(in_front) < 0.01, "follows the view, the same frame");

    // Down on the floor in front.
    look_down(&mut app, -1.0);
    run(&mut app, 0.1);
    assert_eq!(prompt(&mut app), "[E] Put down");
    tap(&mut app, KeyCode::KeyE);
    let down = position(&mut app, "Tape");
    assert!((down.y - 0.07).abs() < 0.01 && down.z < player_z - 0.5, "on the floor: {down}");
    // Heard from where it landed, not from the hands.
    let put_down: Vec<_> = app
        .world_mut()
        .query::<&nos_engine::sound::Voice>()
        .iter(app.world())
        .filter(|v| v.sound() == "Sounds/Doors/door_locked.wav")
        .map(|v| v.place())
        .collect();
    assert!(
        matches!(put_down[..], [SoundPlace::At(at)] if at.distance(down) < 0.01),
        "one put-down sound, where it landed: {put_down:?}"
    );
    run(&mut app, 0.2);
    assert_eq!(prompt(&mut app), "[E] Pick up", "solid again, so the look finds it");

    stop(&mut app);
    assert_eq!(position(&mut app, "Tape"), Vec3::new(0.0, 1.6, -1.5));
}

#[test]
fn nowhere_to_put_it_down_where_something_is() {
    let mut app = app(&[floor(), player(Vec3::ZERO), hands(), pickup()]);
    let player = {
        let mut query = app.world_mut().query_filtered::<Entity, With<PlayerController>>();
        query.single(app.world()).unwrap()
    };
    let look_down = |app: &mut App, pitch: f32| app.world_mut().get_mut::<Pawn>(player).unwrap().pitch = pitch;
    let eyes = app.world().get::<Character>(player).unwrap().eye_height;
    look_down(&mut app, ((1.6 - eyes) / 1.5f32).atan());
    run(&mut app, 0.1);
    tap(&mut app, KeyCode::KeyE);
    // A box on the floor, where the look meets it.
    let mut block = solid(Shape::Cuboid { size: [0.6, 0.02, 0.6] }, Transform::from_xyz(0.0, 0.01, -1.0));
    block.name = "Mat".into();
    let mut post = solid(Shape::Cuboid { size: [0.05, 1.0, 0.05] }, Transform::from_xyz(0.1, 0.5, -1.0));
    post.name = "Post".into();
    spawn_object(app.world_mut(), &block);
    let post = spawn_object(app.world_mut(), &post);
    run(&mut app, 0.3);
    look_down(&mut app, -(eyes / 0.95f32).atan());
    run(&mut app, 0.1);
    assert_eq!(prompt(&mut app), "", "a post stands where it would go");
    app.world_mut().despawn(post);
    run(&mut app, 0.2);
    assert_eq!(prompt(&mut app), "[E] Put down", "room for it now");
}

#[test]
fn door_waits_for_someone_in_its_way() {
    let mut app = app(&[floor(), player(Vec3::ZERO), hands(), door(&[])]);
    walk(&mut app, 0.6);
    tap(&mut app, KeyCode::KeyE);
    run(&mut app, 1.0);
    // A physics object where it swings back through, stuck there (one that
    // can move is pushed aside by the door).
    let mut crate_ = solid(Shape::Cuboid { size: [0.3, 1.0, 0.3] }, Transform::from_xyz(-0.1, 0.5, -2.6)).with_physics(10.0);
    crate_.name = "Crate".into();
    if let Some(physics) = &mut crate_.physics {
        (physics.lock_move, physics.lock_turn) = ([true; 3], [true; 3]);
    }
    let crate_ = spawn_object(app.world_mut(), &crate_);
    run(&mut app, 0.3);
    // Look right, at the open door, to close it.
    let mut players = app.world_mut().query_filtered::<&mut Pawn, With<PlayerController>>();
    players.single_mut(app.world_mut()).unwrap().yaw = -0.44;
    run(&mut app, 0.1);
    assert_eq!(prompt(&mut app), "[E] Close");
    tap(&mut app, KeyCode::KeyE);
    run(&mut app, 1.0);
    let held_open = position(&mut app, "Door");
    assert!(held_open.z < -2.3, "still open, not swung through it: {held_open}");

    app.world_mut().despawn(crate_);
    run(&mut app, 1.5);
    let (door, me) = (position(&mut app, "Door"), position(&mut app, "Player"));
    assert!(door.distance(Vec3::new(0.0, 1.1, -2.0)) < 0.01, "shut once it's gone: {door} {me}");
}

#[test]
fn door_doesnt_wait_for_other_moving_parts() {
    // The Apartment's "Door Sweep" filter (Project Settings > Collision):
    // characters and physics objects stop a door, other movable objects don't
    // (another door swinging into it would leave both waiting).
    let project = ProjectSettings::load(&project_file());
    let sweep = project.collision.filter("Door Sweep").expect("the Apartment's filter");
    let does = |kind: &str| sweep.response_to(kind, &project.collision);
    use nos_engine::collision::CollisionResponse::{Ignore, Overlap};
    assert_eq!(["Character", "Physics Object", "Movable", "Static"].map(does), [Overlap, Overlap, Ignore, Ignore]);

    let mut app = app(&[floor(), player(Vec3::ZERO), hands(), door(&[])]);
    walk(&mut app, 0.6);
    tap(&mut app, KeyCode::KeyE);
    run(&mut app, 1.0);
    // A movable part (not physics) where it swings back through.
    let mut part = solid(Shape::Cuboid { size: [0.3, 1.0, 0.3] }, Transform::from_xyz(-0.1, 0.5, -2.6));
    part.name = "Part".into();
    spawn_object(app.world_mut(), &part);
    run(&mut app, 0.3);
    let mut players = app.world_mut().query_filtered::<&mut Pawn, With<PlayerController>>();
    players.single_mut(app.world_mut()).unwrap().yaw = -0.44;
    run(&mut app, 0.1);
    tap(&mut app, KeyCode::KeyE);
    run(&mut app, 1.5);
    let door = position(&mut app, "Door");
    assert!(door.distance(Vec3::new(0.0, 1.1, -2.0)) < 0.01, "shut, not waiting for it: {door}");
}

/// The fridge hums from itself: its sound is a component of it (it was an object of its
/// own beside it), where that object was.
#[test]
fn the_fridge_hums_from_its_own_component() {
    let level = Level::load(&level_path("Apartment")).unwrap();
    assert!(level.objects.iter().all(|o| o.name != "Sound: Fridge"), "no longer an object of its own");
    let fridge = level.objects.iter().find(|o| o.name == "Fridge").expect("the kitchen's fridge");
    let [hum] = fridge.components.as_slice() else { panic!("{:?}", fridge.components) };
    assert_eq!(hum.name, "Hum");
    let ObjectKind::Sound(source) = &hum.kind else { panic!("{:?}", hum.kind) };
    assert!(source.looping && source.auto_play && source.sound.ends_with("fridge_hum.wav"));
    let at = Transform::from(&fridge.transform) * Transform::from(&hum.transform);
    assert!(at.translation.distance(Vec3::new(-4.55, 0.9, -4.4)) < 1e-4, "where it was: {}", at.translation);

    let mut app = app(&[fridge.clone()]);
    let fridge = app.world_mut().query_filtered::<Entity, With<LevelObject>>().single(app.world()).unwrap();
    let [hum] = nos_engine::level::components::component_entities(app.world(), fridge)[..] else { panic!("one component") };
    assert_eq!(app.world().get::<Name>(hum).map(Name::as_str), Some("Hum"));
    assert!(app.world().get::<nos_engine::sound::SoundSource>(hum).is_some(), "it plays");
    let heard_at = app.world().get::<GlobalTransform>(hum).unwrap().translation();
    assert!(heard_at.distance(Vec3::new(-4.55, 0.9, -4.4)) < 1e-4, "{heard_at}");
}

/// The TV hisses from itself: its static is a component of the TV Stand (it was an
/// object of its own in front of it), where that object was; the Haunted TV prefab's
/// the same.
#[test]
fn the_tv_hisses_from_its_own_component() {
    let level = Level::load(&level_path("Apartment")).unwrap();
    assert!(level.objects.iter().all(|o| o.name != "Sound: TV Static"), "no longer an object of its own");
    let stand = level.objects.iter().find(|o| o.name == "TV Stand").expect("the living room's TV");
    let [hiss] = stand.components.as_slice() else { panic!("{:?}", stand.components) };
    assert_eq!(hiss.name, "TV Static");
    let ObjectKind::Sound(source) = &hiss.kind else { panic!("{:?}", hiss.kind) };
    assert!(source.looping && source.auto_play && source.sound.ends_with("tv_static.wav"));
    let at = Transform::from(&stand.transform) * Transform::from(&hiss.transform);
    assert!(at.translation.distance(Vec3::new(-4.5, 0.9, 1.6)) < 1e-4, "where it was: {}", at.translation);

    let prefab = nos_engine::prefab::Prefab::load(&asset_root().join("Meshes/Living Room/Living Room Furniture/Haunted TV.prefab.ron")).unwrap();
    let names: Vec<&str> = prefab.objects.iter().map(|o| o.name.as_str()).collect();
    assert_eq!(names, ["TV", "TV Glow"]);
    assert_eq!(prefab.objects[0].components, stand.components, "the same static on the prefab's TV");
}

#[test]
fn nothing_movable_is_in_an_apartment_doors_swing() {
    // Doors swing through movable objects that don't simulate physics (their
    // "Door Sweep" filter ignores them), so none may stand where one swings:
    // the half circle on the door's side of its hinge, out to its width.
    let level = Level::load(&level_path("Apartment")).unwrap();
    let doors: Vec<&LevelObjectData> =
        level.objects.iter().filter(|o| o.actor.as_ref().is_some_and(|a| a.class == "Door")).collect();
    assert_eq!(doors.len(), 2);
    let solid = |kind: &ObjectKind| matches!(kind, ObjectKind::Primitive { .. } | ObjectKind::Model { .. } | ObjectKind::Tv { .. });
    for door in doors {
        let at = Transform::from(&door.transform);
        let fields = &door.actor.as_ref().unwrap().fields;
        let hinge: f32 = fields.get("hinge").and_then(|v| v.clone().into_rust().ok()).unwrap_or(0.5);
        let hinge_at = at.transform_point(Vec3::X * hinge);
        let toward_door = at.rotation * Vec3::X * -hinge.signum();
        let reach = hinge.abs() * 2.0 + 0.2;
        for other in &level.objects {
            let left_out = other.name == door.name || other.static_geometry || other.physics.is_some() || other.collision_settings().filter == "No Collision";
            if left_out || !solid(&other.kind) {
                continue;
            }
            let offset = Vec3::from(other.transform.translation) - hinge_at;
            let flat = Vec3::new(offset.x, 0.0, offset.z);
            let in_swing = flat.length() < reach && flat.dot(toward_door) > -0.1 && offset.y.abs() < 2.0;
            assert!(!in_swing, "{} stands where {} swings", other.name, door.name);
        }
    }
}

/// The box an EventZone is given in Details: 2 x 3 x 2 m, only characters.
fn zone_volume() -> CollisionVolume {
    CollisionVolume { filter: "Overlap Characters".into(), ..CollisionVolume::cuboid(Vec3::new(1.0, 1.5, 1.0)) }
}

#[test]
fn locked_door_ignores_the_player_but_not_events() {
    let zone = LevelObjectData::new("Zone", Transform::from_xyz(0.0, 1.0, 3.0), ObjectKind::Empty)
        .with_actor(actor(
            "EventZone",
            &[("tell", r#"[{"object": "Door", "event": "open"}]"#), ("delay", "0.5")],
        ))
        .with_volume(zone_volume());
    let objects = [floor(), player(Vec3::ZERO), hands(), door(&[("locked", "true")]), zone];
    let mut app = app(&objects);
    tap(&mut app, KeyCode::KeyE);
    run(&mut app, 0.5);
    assert_eq!(position(&mut app, "Door").x, 0.0);

    // Walk back into the zone.
    key(&mut app, KeyCode::KeyS, ButtonState::Pressed);
    run(&mut app, 0.6);
    key(&mut app, KeyCode::KeyS, ButtonState::Released);
    assert_eq!(position(&mut app, "Door").x, 0.0, "waits for the delay");
    run(&mut app, 1.5);
    assert!(position(&mut app, "Door").x > 0.4);
}

#[test]
fn zone_tells_every_object_with_its_tag() {
    let zone = LevelObjectData::new("Zone", Transform::from_xyz(0.0, 1.0, 0.0), ObjectKind::Empty)
        .with_actor(actor("EventZone", &[("tag", "\"Door\""), ("tag_event", "\"open\"")]))
        .with_volume(zone_volume());
    let tagged = |mut door: LevelObjectData, name: &str, x: f32, tag: &str| {
        door.name = name.into();
        door.transform.translation[0] = x;
        door.tags = vec![tag.into()];
        door
    };
    let objects = [
        floor(),
        player(Vec3::ZERO),
        hands(),
        tagged(door(&[]), "Door", 0.0, "Door"),
        tagged(door(&[]), "Back Door", 5.0, "Door"),
        tagged(door(&[]), "Cupboard", -5.0, "Cupboard"),
        zone,
    ];
    let mut app = app(&objects);
    run(&mut app, 1.5);
    assert!(position(&mut app, "Door").x > 0.4);
    assert!(position(&mut app, "Back Door").x > 5.4);
    assert_eq!(position(&mut app, "Cupboard").x, -5.0, "not tagged Door");
}

#[test]
fn zone_adds_its_prefab_where_it_is_told() {
    let zone = |name: &str, x: f32, fields: &[(&str, &str)]| {
        LevelObjectData::new(name, Transform::from_xyz(x, 1.0, 0.0), ObjectKind::Empty)
            .with_actor(actor("EventZone", fields))
            .with_volume(zone_volume())
    };
    let crate_prefab = ("prefab", "\"Meshes/Storage/Crate.prefab.ron\"");
    let shelf = LevelObjectData::new("Shelf", Transform::from_xyz(3.0, 0.0, -2.0), ObjectKind::Empty);
    let objects = [
        floor(),
        player(Vec3::ZERO),
        zone("Zone", 0.0, &[crate_prefab, ("prefab_at", "\"Shelf\""), ("delay", "1.0")]),
        // Without a place: on the floor under the zone, not in the air at its middle.
        zone("Lamp Zone", 0.0, &[("prefab", "\"Lights/Standby Lamp.prefab.ron\"")]),
        // Far from the player: never walked into.
        zone("Far Zone", 20.0, &[crate_prefab]),
        shelf,
    ];
    let mut app = app(&objects);
    let crates = |app: &mut App| -> Vec<Vec3> {
        let mut query = app.world_mut().query::<(&Name, &Transform)>();
        query.iter(app.world()).filter(|(name, _)| name.as_str() == "Crate").map(|(_, at)| at.translation).collect()
    };
    // 0.3 s gone already (`app`).
    run(&mut app, 0.3);
    assert!(crates(&mut app).is_empty(), "waits for the delay");
    run(&mut app, 0.6);
    let made = crates(&mut app);
    assert_eq!(made.len(), 1, "{made:?}");
    // On the shelf's place, the crate's own height above it (it may have begun to settle).
    assert!(made[0].xz().abs_diff_eq(Vec2::new(3.0, -2.0), 0.05), "{}", made[0]);
    let lamp = {
        let mut query = app.world_mut().query::<(&Name, &Transform)>();
        query.iter(app.world()).find(|(name, _)| name.as_str() == "Standby Lamp").map(|(_, at)| at.translation)
    };
    // 2.2 m above the floor in the prefab; the zone's middle is 1 m up.
    assert!(lamp.is_some_and(|at| at.abs_diff_eq(Vec3::new(0.0, 2.2, 0.0), 0.01)), "{lamp:?}");
    stop(&mut app);
    assert!(crates(&mut app).is_empty(), "gone on Stop");
}

#[test]
fn zone_throws_its_push_at_the_player() {
    let mut thrown = ball("Crate", 4.0);
    thrown.transform.translation = [4.0, 0.25, 0.0];
    thrown.physics.as_mut().unwrap().gravity = 1.0;
    let objects = [
        floor(),
        player(Vec3::ZERO),
        thrown,
        LevelObjectData::new("Zone", Transform::from_xyz(0.0, 1.0, 0.0), ObjectKind::Empty)
            .with_actor(actor("EventZone", &[("push", "\"Crate\""), ("push_speed", "3.0")]))
            .with_volume(zone_volume()),
    ];
    let mut app = app(&objects);
    run(&mut app, 0.3);
    // Thrown toward the player, who stood in the zone from the start.
    let at = transform_of(&mut app, "Crate").translation;
    assert!(at.x < 3.3 && at.z.abs() < 0.05, "{at}");
}

/// The level object called `name`.
fn object_named(app: &mut App, name: &str) -> Entity {
    let mut query = app.world_mut().query_filtered::<(Entity, &Name), With<LevelObject>>();
    query.iter(app.world()).find(|(_, n)| n.as_str() == name).unwrap_or_else(|| panic!("no {name}")).0
}

/// Whether the object called `name` is hidden in the game.
fn hidden(app: &mut App, name: &str) -> bool {
    let found = object_named(app, name);
    app.world().get::<HiddenInGame>(found).is_some()
}

/// A point light that lights in real time.
fn lamp(name: &str) -> LevelObjectData {
    let light = ObjectKind::PointLight {
        color: [1.0; 3],
        intensity: 1.0,
        range: 4.0,
        mode: nos_engine::render::LightMobility::Dynamic,
        length: 0.0,
        shadows: false,
        fog_glow: 1.0,
        fades_evenly: false,
        fade_curve: nos_engine::render::FADE_CURVE,
        shine: 1.0,
        bounce: 1.0,
        bulb_size: 0.0,
        shadow_offset: nos_engine::render::SHADOW_OFFSET,
        shadow_offset_on_slopes: nos_engine::render::SHADOW_OFFSET_ON_SLOPES,
        shadows_in_fog: true,
        warmth: nos_engine::render::WHITE_WARMTH,
        colour_from_warmth: false,
        groups: Default::default(),
    };
    LevelObjectData::new(name, Transform::from_xyz(0.0, 2.5, 0.0), light)
}

#[test]
fn zone_tells_each_object_its_event_shows_a_line_and_moves_a_thing() {
    let tell = r#"[{"object": "Door", "event": "open"}, {"object": "Lamp", "event": "turn_off"},
        {"object": "Vase", "event": "hide"}, {"object": "Gone", "event": "open"}, {"object": "Lamp", "event": ""}]"#;
    let fields = [
        ("tell", tell),
        ("text", r#""Behind you.""#),
        ("text_seconds", "1.0"),
        ("move", r#""Chair""#),
        ("move_to", r#""Chair Goes Here""#),
        ("move_seconds", "0.5"),
    ];
    let zone = LevelObjectData::new("Zone", Transform::from_xyz(0.0, 1.0, 0.0), ObjectKind::Empty)
        .with_actor(actor("EventZone", &fields))
        .with_volume(zone_volume());
    let thing = |name: &str, at: Transform| LevelObjectData::new(name, at, ObjectKind::Empty);
    let turned = Quat::from_rotation_y(90f32.to_radians());
    let objects = [
        floor(),
        player(Vec3::ZERO),
        door(&[]),
        lamp("Lamp"),
        thing("Vase", Transform::from_xyz(-2.0, 0.0, 0.0)),
        thing("Chair", Transform::from_xyz(2.0, 0.0, 0.0)),
        thing("Chair Goes Here", Transform::from_xyz(3.0, 0.0, 2.0).with_rotation(turned)),
        zone,
    ];
    let mut app = app(&objects);
    // The player stood in it from the start: 0.3 s gone (`app`).
    let lamp = object_named(&mut app, "Lamp");
    assert!(app.world().get::<LightHidden>(lamp).is_some(), "the lamp is off");
    assert!(hidden(&mut app, "Vase"), "the vase hidden");
    assert_eq!(text_of(&mut app, "Zone Text"), "Behind you.");
    let halfway = transform_of(&mut app, "Chair").translation;
    assert!(halfway.x > 2.0 && halfway.x < 3.0, "on its way: {halfway}");
    run(&mut app, 0.6);
    let chair = transform_of(&mut app, "Chair");
    assert!(chair.translation.abs_diff_eq(Vec3::new(3.0, 0.0, 2.0), 0.001), "there: {}", chair.translation);
    assert!(chair.rotation.abs_diff_eq(turned, 0.001), "turned as the place is");
    assert!(position(&mut app, "Door").x > 0.2, "the door opens");
    run(&mut app, 0.5);
    assert!(element(&mut app, "Zone Text").is_none(), "the line is gone after its seconds");
    stop(&mut app);
    assert!(app.world().get::<LightHidden>(lamp).is_none(), "all put back on Stop");
    assert_eq!(transform_of(&mut app, "Chair").translation, Vec3::new(2.0, 0.0, 0.0));
}

/// The screens a zone's lines are on.
fn screens(app: &mut App) -> usize {
    let mut query = app.world_mut().query_filtered::<(), With<nos_engine::widget::ScreenRoot>>();
    query.iter(app.world()).count()
}

#[test]
fn a_zone_entered_again_and_again_leaves_no_screens_behind() {
    let fields = [("once", "false"), ("text", r#""Again.""#), ("text_seconds", "1.0")];
    let zone = LevelObjectData::new("Zone", Transform::from_xyz(0.0, 1.0, 0.0), ObjectKind::Empty)
        .with_actor(actor("EventZone", &fields))
        .with_volume(zone_volume());
    let mut app = app(&[floor(), player(Vec3::new(10.0, 0.0, 0.0)), zone]);
    let before = screens(&mut app);
    let player = object_named(&mut app, "Player");
    for _ in 0..10 {
        app.world_mut().get_mut::<Transform>(player).unwrap().translation = Vec3::ZERO;
        run(&mut app, 0.1);
        app.world_mut().get_mut::<Transform>(player).unwrap().translation = Vec3::new(10.0, 0.0, 0.0);
        run(&mut app, 0.1);
    }
    assert_eq!(text_of(&mut app, "Zone Text"), "Again.", "shown each time");
    assert_eq!(screens(&mut app), before + 1, "one line, on one screen");
    run(&mut app, 1.1);
    assert_eq!(screens(&mut app), before, "gone with its line");
    app.world_mut().get_mut::<Transform>(player).unwrap().translation = Vec3::ZERO;
    run(&mut app, 0.2);
    assert_eq!(screens(&mut app), before + 1);
    stop(&mut app);
    assert_eq!(screens(&mut app), 0, "and on Stop");
}

/// The material the shape `object` is drawn with.
fn drawn_material(app: &mut App, object: Entity) -> (AssetId<nos_engine::render::NosMaterial>, nos_engine::render::NosMaterial) {
    let handle = app.world().get::<MeshMaterial3d<nos_engine::render::NosMaterial>>(object).expect("a shape").0.clone();
    (handle.id(), app.world().resource::<Assets<nos_engine::render::NosMaterial>>().get(&handle).expect("made").clone())
}

/// The Apartment's living room as saved: faint dust motes by the window, a Particles
/// object playing Dust Motes with its own values for the system's parameters (half its
/// Amount, a moonlit Tint), set in Properties and kept in the level; Stop keeps them.
#[test]
fn apartment_dust_motes_play_with_the_levels_own_parameter_values() {
    use nos_engine::particles::{parameter_value, particles_out, ParameterValue, ParticlesPlugin};
    let level = Level::load(&level_path("Apartment")).unwrap();
    let mut app = game_app((GamePlugin, ParticlesPlugin));
    app.init_asset::<bevy::gltf::Gltf>();
    app.init_resource::<nos_engine::bake::BakeCountdown>().init_resource::<CurrentLevel>();
    replace_level(app.world_mut(), &level);
    until_loaded(&mut app);
    run(&mut app, 0.5);
    let motes = object_named(&mut app, "Dust Motes");
    assert_eq!(parameter_value(app.world(), motes, "Amount"), Some(ParameterValue::Number(0.5)), "the level's, not the default 1");
    assert_eq!(parameter_value(app.world(), motes, "Tint"), Some(ParameterValue::Colour([0.8, 0.86, 1.0, 1.0])));
    let out = particles_out(app.world(), motes);
    // A steady emitter starts as if there a while: about its rate (12 x 0.5) times its life (6 to 10 s).
    assert!((20..=90).contains(&out), "a few dozen, half as many as its own rate gives: {out}");
    stop(&mut app);
    assert_eq!(parameter_value(app.world(), motes, "Amount"), Some(ParameterValue::Number(0.5)), "kept through Stop");
}

/// The Apartment's kitchen as saved: walking in once the tape has been picked up
/// turns its ceiling light off (its baked neon stays), the buzz stops, the tube goes
/// dark (its own copy of its material, the glow off: the Apartment's GlowSwitch) with
/// sparks and smoke from it (its particle system: the sparks die on the kitchen floor
/// and counters, a splash of sparklets bouncing off where they hit and a wisp of smoke
/// where each burns out or lands), a stool slides behind the player, a
/// line says so; at Stop the tube glows again.
#[test]
fn apartment_kitchen_ceiling_light_goes_off_when_the_player_walks_in() {
    use nos_engine::particles::{particle_places, particles_out, particles_out_of, ParticlesPlugin, SpawnedParticles};
    let mut level = Level::load(&level_path("Apartment")).unwrap();
    // With materials drawn from their files.
    let mut app = game_app((GamePlugin, nos_engine::look::LookPlugin, ParticlesPlugin));
    app.world_mut().spawn(player_camera());
    app.init_asset::<bevy::gltf::Gltf>();
    for object in &mut level.objects {
        if object.name == "Player" {
            // In the living room, by the kitchen.
            object.transform = (&Transform::from_xyz(-2.0, 0.0, 0.5)).into();
        }
    }
    app.init_resource::<nos_engine::bake::BakeCountdown>().init_resource::<CurrentLevel>();
    replace_level(app.world_mut(), &level);
    until_loaded(&mut app);
    run(&mut app, 1.0);
    let light = object_named(&mut app, "Ceiling Tube Light");
    let stool = transform_of(&mut app, "Stool 2");
    assert!(app.world().get::<LightHidden>(light).is_none(), "on while the player isn't in the kitchen");
    let tube = object_named(&mut app, "Ceiling Tube");
    let (shared, lit) = drawn_material(&mut app, tube);
    assert!(lit.unlit, "the tube glows: its material, an instance of Neon");
    let lit_colour = lit.base_color.to_srgba();
    assert!((lit_colour.red - 0.9).abs() < 0.01 && (lit_colour.green - 1.0).abs() < 0.01, "the instance's colour: {lit_colour:?}");
    // In.
    let player = object_named(&mut app, "Player");
    app.world_mut().get_mut::<Transform>(player).unwrap().translation = Vec3::new(-2.0, 0.0, -3.0);
    run(&mut app, 1.5);
    assert!(app.world().get::<LightHidden>(light).is_none(), "not before the tape");
    // As the tape's Pickup does, picked up (conditions.rs).
    app.world_mut().resource_mut::<nos_engine::saves::GameValues>().set_flag("tape taken", true);
    run(&mut app, 0.5);
    assert!(app.world().get::<LightHidden>(light).is_none(), "waits its delay");
    run(&mut app, 1.0);
    assert!(app.world().get::<LightHidden>(light).is_some(), "the ceiling light is off");
    run(&mut app, 0.1);
    let (own, dark) = drawn_material(&mut app, tube);
    assert!(!dark.unlit && own != shared, "the tube dark, its own copy of its material");
    assert!((dark.base_color.to_srgba().red - 0.9 * 0.6).abs() < 0.01, "dimmed: {:?}", dark.base_color);
    assert!(!hidden(&mut app, "Ceiling Tube"), "still there, dark: no copy of it to swap to");
    let played: Vec<(Entity, String)> =
        app.world_mut().query::<(Entity, &SpawnedParticles)>().iter(app.world()).map(|(e, p)| (e, p.system.clone())).collect();
    let tube_sparks: Vec<Entity> = played.iter().filter(|(_, file)| file == "Particles/Tube Sparks.particles.ron").map(|(e, _)| *e).collect();
    assert_eq!(tube_sparks.len(), 1, "{played:?}");
    assert!(played.iter().all(|(_, file)| file == "Particles/Tube Sparks.particles.ron" || file == "Particles/Spark Splash.particles.ron"), "{played:?}");
    let sparks = tube_sparks[0];
    // The zone sets the system's Amount, its sparks' burst 40 times it.
    let amount = nos_engine::particles::parameter_value(app.world(), sparks, "Amount");
    assert_eq!(amount, Some(nos_engine::particles::ParameterValue::Number(1.5)), "set by the zone");
    let at_tube = transform_of(&mut app, "Ceiling Tube").translation;
    let places = particle_places(app.world(), sparks);
    // It fired within the last second: the smoke's 10 out, sparks among them (some gone),
    // under the tube across and falling from it.
    let from_tube = |at: &Vec3| at.xz().distance(at_tube.xz()) < 1.5 && at.y < at_tube.y + 0.3;
    assert!(places.len() >= 20 && places.iter().all(from_tube), "from the tube: {} {places:?}", places.len());
    assert_eq!(text_of(&mut app, "Zone Text"), "Something moved behind you.");
    let moved = transform_of(&mut app, "Stool 2");
    let place = transform_of(&mut app, "Stool 2 Moved Here");
    assert!(moved.translation.distance(stool.translation) > 0.5 && moved.translation.abs_diff_eq(place.translation, 0.01), "{moved:?}");
    // Each spark leaves a wisp of smoke, more than half of them, where it burns out or
    // lands: never under the floor (its top at 0), some on it; where they hit, splashes.
    let (mut wisps, mut lowest, mut on_floor, mut splashes) = (0, f32::INFINITY, 0, Vec::new());
    for _ in 0..60 {
        run(&mut app, 1.0 / 60.0);
        wisps = wisps.max(particles_out_of(app.world(), sparks, 2));
        let places = particle_places(app.world(), sparks);
        lowest = places.iter().map(|at| at.y).fold(lowest, f32::min);
        on_floor = on_floor.max(places.iter().filter(|at| at.y < 0.25).count());
        let mut spawned = app.world_mut().query::<(Entity, &SpawnedParticles)>();
        for (splash, file) in spawned.iter(app.world()) {
            if file.system == "Particles/Spark Splash.particles.ron" && !splashes.contains(&splash) {
                splashes.push(splash);
            }
        }
    }
    assert!(wisps >= 15, "the sparks' wisps: {wisps}");
    assert!(lowest > -0.01, "nothing through the floor: {lowest}");
    assert!(on_floor >= 3, "wisps of the sparks that landed, on the floor: {on_floor} lowest {lowest} splashes {}", splashes.len());
    assert!(splashes.len() >= 5, "sparklets where sparks hit: {}", splashes.len());
    run(&mut app, 2.0);
    assert!(element(&mut app, "Zone Text").is_none(), "the line goes");
    assert!(particles_out(app.world(), sparks) > 0, "its smoke still hangs there");
    let below = particle_places(app.world(), sparks).iter().map(|at| at.y).fold(f32::INFINITY, f32::min);
    assert!(below > 1.0, "drifting under the ceiling, not fallen: {below}");
    run(&mut app, 5.0);
    assert!(app.world().get_entity(sparks).is_err(), "gone once done");
    stop(&mut app);
    run(&mut app, 0.1);
    let (again, glows) = drawn_material(&mut app, tube);
    assert!(glows.unlit && again == shared, "at Stop it glows again, sharing its material");
}

/// The kitchen's GlowSwitch set to start dark is dark as play begins (once its material
/// file is read, so it knows its lit glow), and a "toggle" lights it again
/// as its file has it: the scare's Tell changed to toggle it.
#[test]
fn apartment_glow_switch_started_dark_lights_again() {
    // As saved, with the tube's start_off ticked and the scare's Tell toggling it.
    let text = std::fs::read_to_string(level_path("Apartment")).unwrap();
    let (dark_field, tell) = (
        ("class: \"GlowSwitch\",\n                fields: {}", "class: \"GlowSwitch\",\n                fields: {\"start_off\": true}"),
        ("\"event\": \"turn_off\",\n                            \"object\": \"Ceiling Tube\",", "\"event\": \"toggle\",\n                            \"object\": \"Ceiling Tube\","),
    );
    assert!(text.matches(dark_field.0).count() == 1 && text.matches(tell.0).count() == 1, "the level as this test knows it");
    let mut level = Level::from_ron(&text.replace(dark_field.0, dark_field.1).replace(tell.0, tell.1)).unwrap();
    let mut app = game_app((GamePlugin, nos_engine::look::LookPlugin));
    app.world_mut().spawn(player_camera());
    app.init_asset::<bevy::gltf::Gltf>();
    for object in &mut level.objects {
        if object.name == "Player" {
            object.transform = (&Transform::from_xyz(-2.0, 0.0, -3.0)).into();
        }
    }
    app.init_resource::<nos_engine::bake::BakeCountdown>().init_resource::<CurrentLevel>();
    replace_level(app.world_mut(), &level);
    until_loaded(&mut app);
    let tube = object_named(&mut app, "Ceiling Tube");
    let (_, dark) = drawn_material(&mut app, tube);
    assert!(!dark.unlit && (dark.base_color.to_srgba().red - 0.9 * 0.6).abs() < 0.01, "dark from the start: {:?}", dark.base_color);
    app.world_mut().resource_mut::<nos_engine::saves::GameValues>().set_flag("tape taken", true);
    run(&mut app, 1.5);
    let (_, lit) = drawn_material(&mut app, tube);
    let colour = lit.base_color.to_srgba();
    assert!(lit.unlit && (colour.red - 0.9).abs() < 0.01 && (colour.green - 1.0).abs() < 0.01, "lit again, as its file: {colour:?}");
}

/// The kitchen's GlowSwitch turned off and on again as play begins: it glows as its file has it (on, its slot is given its
/// file again; nothing it remembered). The scare's zone set to fire at once.
#[test]
fn apartment_glow_switch_turned_off_early_lights_again() {
    let text = std::fs::read_to_string(level_path("Apartment")).unwrap();
    let call = "\"event\": \"turn_off\",\n                            \"object\": \"Ceiling Tube\",\n                        },";
    let changes = [
        ("\"delay\": 0.8,", "\"delay\": 0.0,".to_owned()),
        ("\"needs_flag\": \"tape taken\",", String::new()),
        ("\"unless_seen\": \"Ceiling Tube\",", String::new()),
        (call, format!("{call}\n                        {{\"event\": \"turn_on\", \"object\": \"Ceiling Tube\"}},")),
    ];
    let mut changed = text.clone();
    for (old, new) in &changes {
        assert_eq!(text.matches(old).count(), 1, "the level as this test knows it: {old}");
        changed = changed.replace(old, new);
    }
    let mut level = Level::from_ron(&changed).unwrap();
    let mut app = game_app((GamePlugin, nos_engine::look::LookPlugin));
    app.world_mut().spawn(player_camera());
    app.init_asset::<bevy::gltf::Gltf>();
    for object in level.objects.iter_mut().filter(|object| object.name == "Player") {
        // In the zone as play starts.
        object.transform = (&Transform::from_xyz(-2.0, 0.0, -3.0)).into();
    }
    app.init_resource::<nos_engine::bake::BakeCountdown>().init_resource::<CurrentLevel>();
    replace_level(app.world_mut(), &level);
    until_loaded(&mut app);
    run(&mut app, 0.5);
    assert_eq!(text_of(&mut app, "Zone Text"), "Something moved behind you.", "the zone fired");
    run(&mut app, 0.5);
    let tube = object_named(&mut app, "Ceiling Tube");
    let (_, lit) = drawn_material(&mut app, tube);
    let colour = lit.base_color.to_srgba();
    assert!(lit.unlit && (colour.red - 0.9).abs() < 0.01 && (colour.green - 1.0).abs() < 0.01, "lit, as its file: {colour:?}");
}

/// No Baked or Both light in the Apartment is attached to something Movable, where its
/// baked light would stay behind if that moved, and nothing loading it warns of that.
#[test]
fn apartment_baked_lights_are_on_nothing_movable() {
    use nos_engine::render::LightMobility;
    let level = Level::load(&level_path("Apartment")).unwrap();
    let object = |name: &str| level.objects.iter().find(|o| o.name == name).unwrap_or_else(|| panic!("no {name}"));
    for light in &level.objects {
        let (ObjectKind::PointLight { mode, .. } | ObjectKind::SpotLight { mode, .. }) = light.kind else { continue };
        let Some(on) = light.attach.as_ref().filter(|_| mode != LightMobility::Dynamic) else { continue };
        assert!(object(&on.to).static_geometry, "{} is a {mode:?} light on {}, which is Movable", light.name, on.to);
    }
    let mut app = app(&[]);
    app.init_asset::<bevy::gltf::Gltf>();
    app.init_resource::<nos_engine::bake::BakeCountdown>().init_resource::<CurrentLevel>();
    replace_level(app.world_mut(), &level);
    run(&mut app, 0.1);
    let world = app.world_mut();
    let mut attached = world.query_filtered::<(Entity, &ChildOf), With<nos_engine::level::LevelAttach>>();
    let attached: Vec<(Entity, Entity)> = attached.iter(world).map(|(e, of)| (e, of.parent())).collect();
    for (child, parent) in attached {
        assert_eq!(nos_engine::actor::mobility_warning(app.world(), child, parent), None);
    }
}

#[test]
fn apartment_doors_and_things_have_tags() {
    let level = Level::load(&level_path("Apartment")).unwrap();
    let tagged = |tag: &str| -> Vec<String> {
        let has = |o: &&LevelObjectData| o.tags.iter().any(|t| nos_engine::level::tag_matches(t, tag));
        level.objects.iter().filter(has).map(|o| o.name.clone()).collect()
    };
    assert_eq!(tagged("Door"), ["Bedroom Door", "Storage Door"]);
    // Characters find their way through them, and are told as they come to them
    // (the Stalker opens them on its way).
    for door in level.objects.iter().filter(|o| o.actor.as_ref().is_some_and(|a| a.class == "Door")) {
        assert!(!door.affects_navigation && door.navigation_link, "{}: not in the mesh, a Navigation Link", door.name);
    }
    assert_eq!(tagged("Keypad"), ["Bedroom Keypad"]);
    assert_eq!(tagged("Pickup"), ["Tape", "Bedroom Key"]);
    assert_eq!(tagged("Item"), ["Tape", "Bedroom Key"]);
}

#[test]
fn apartment_event_zones_have_volumes() {
    let level = Level::load(&level_path("Apartment")).unwrap();
    let zones: Vec<&LevelObjectData> =
        level.objects.iter().filter(|o| o.actor.as_ref().is_some_and(|a| a.class == "EventZone")).collect();
    assert_eq!(zones.len(), 9);
    for zone in zones {
        let volume = zone.volume.as_ref().unwrap_or_else(|| panic!("{} has no volume", zone.name));
        assert_eq!(volume.filter, "Overlap Characters", "{}: only the player and characters", zone.name);
    }
}

/// The element called `name` (made from code), and what it holds.
fn element(app: &mut App, name: &str) -> Option<(Entity, nos_engine::widget::Element)> {
    use nos_engine::widget::WidgetElement;
    let mut query = app.world_mut().query::<(Entity, &WidgetElement)>();
    query.iter(app.world()).find(|(_, e)| e.0.name == name).map(|(e, w)| (e, w.0.clone()))
}

/// What a text or text box made from code says; "" if there's none.
fn text_of(app: &mut App, name: &str) -> String {
    use nos_engine::widget::ElementKind;
    element(app, name)
        .map(|(_, e)| match e.kind {
            ElementKind::TextBox(look) => look.text.text,
            _ => look_of(&e).text,
        })
        .unwrap_or_default()
}

/// The root an element made from code is in.
fn root_of(app: &App, mut element: Entity) -> Entity {
    while let Some(parent) = app.world().get::<nos_engine::widget::ElementOf>(element) {
        element = parent.0;
    }
    element
}

/// What plays on an element: its blinks, fades and moves.
fn animations_of(app: &App, element: Entity) -> Vec<nos_engine::widget::Change> {
    let playing = app.world().get::<nos_engine::widget::ElementAnimations>(element);
    playing.map(|a| a.changes().map(|(c, ..)| c.clone()).collect()).unwrap_or_default()
}

#[test]
fn keypad_shows_the_code_and_unlocks_its_door() {
    use nos_engine::widget::{ElementKind, PanelRoot, WidgetEvent, WidgetPlugin, WidgetSays};
    let mut app = game_app((GamePlugin, WidgetPlugin));
    app.world_mut().spawn(player_camera());
    let keypad = LevelObjectData::new("Keypad", Transform::from_xyz(2.0, 1.0, 0.0), ObjectKind::Panel(default()))
        .with_actor(actor("Keypad", &[("door", "\"Door\""), ("code", "\"1999\"")]));
    for object in [floor(), player(Vec3::ZERO), hands(), door(&[("locked", "true")])] {
        spawn_object(app.world_mut(), &object);
    }
    let keypad = spawn_object(app.world_mut(), &keypad);
    run(&mut app, 0.3);
    // Made from C++ on its own panel: a display over twelve keys.
    let (code, _) = element(&mut app, "Code").expect("the keypad makes its display");
    assert_eq!(app.world().get::<PanelRoot>(root_of(&app, code)), Some(&PanelRoot(keypad)));
    let (grid, keys) = element(&mut app, "Keys").unwrap();
    assert!(matches!(keys.kind, ElementKind::Grid { columns: 3, .. }));
    let pressable: Vec<String> = ["1", "2", "3", "4", "5", "6", "7", "8", "9", "*", "0", "#"]
        .iter()
        .filter(|k| element(&mut app, &format!("Key{k}")).is_some_and(|(e, b)| matches!(b.kind, ElementKind::Button(_)) && root_of(&app, e) == root_of(&app, grid)))
        .map(|k| k.to_string())
        .collect();
    assert_eq!(pressable.len(), 12, "{pressable:?}");
    // What looking at a key and pressing E sends (Hands aims the widget pointer
    // and presses it: `hands_press_a_panels_button_with_e` covers that part).
    let press = |app: &mut App, keys: &str| {
        for key in keys.chars() {
            let (button, _) = element(app, &format!("Key{key}")).unwrap();
            let says = WidgetSays::Clicked;
            app.world_mut().send_event(WidgetEvent { widget: Entity::PLACEHOLDER, part: String::new(), says, element: Some(button) });
            run(app, 0.05);
        }
    };
    press(&mut app, "12");
    assert_eq!(text_of(&mut app, "Code"), "12", "what's typed shows");
    press(&mut app, "34");
    run(&mut app, 1.0);
    assert_eq!(text_of(&mut app, "Code"), "1234", "the wrong code stays until the next key");
    assert_eq!(position(&mut app, "Door").x, 0.0, "wrong code");
    press(&mut app, "19*");
    assert_eq!(text_of(&mut app, "Code"), "");
    press(&mut app, "#1999");
    assert_eq!(text_of(&mut app, "Code"), "1999", "# types nothing");
    run(&mut app, 1.0);
    assert_eq!(position(&mut app, "Door").x, 0.0, "unlocked, not opened by itself");
    tap(&mut app, KeyCode::KeyE);
    run(&mut app, 1.0);
    assert!(position(&mut app, "Door").x > 0.4, "the player opens it");

    stop(&mut app);
    assert!(element(&mut app, "Code").is_none(), "gone on Stop");
}

#[test]
fn camcorder_shows_its_widget_and_runs_the_clock() {
    use nos_engine::widget::{Change, ElementKind, ScreenRoot, WidgetPlugin};
    let mut app = game_app((GamePlugin, WidgetPlugin));
    let camcorder = LevelObjectData::new("Camcorder", Transform::default(), ObjectKind::Empty)
        .with_actor(actor("Camcorder", &[("start", "\"23:59:58\""), ("label", "\"CAM 3\"")]));
    spawn_object(app.world_mut(), &camcorder);
    run(&mut app, 0.5);
    let (clock, _) = element(&mut app, "Clock").expect("the camcorder makes its widget");
    assert!(app.world().get::<ScreenRoot>(root_of(&app, clock)).is_some(), "over the player's view");
    assert_eq!(text_of(&mut app, "Clock"), "23:59:58");
    assert_eq!(text_of(&mut app, "Label"), "CAM 3");
    assert_eq!(text_of(&mut app, "Date"), "OCT. 31 1998");
    assert_eq!(text_of(&mut app, "RecText"), "REC");
    let (dot, _) = element(&mut app, "RecDot").unwrap();
    assert_eq!(animations_of(&app, dot), [Change::Blink { every: 1.0, shown: 0.6 }], "the red dot blinks");
    let (_, battery) = element(&mut app, "Battery").unwrap();
    assert!(matches!(battery.kind, ElementKind::Border { edge_width: 2.0, .. }));
    assert!(["Cell1", "Cell2", "Cell3"].iter().all(|c| element(&mut app, c).is_some()), "three cells");

    run(&mut app, 2.0);
    assert_eq!(text_of(&mut app, "Clock"), "00:00:00", "a second at a time, round midnight");
    assert_eq!(element(&mut app, "Clock").unwrap().0, clock, "the same text, changed in place");
    stop(&mut app);
    assert!(element(&mut app, "Clock").is_none(), "gone on stop");
}

#[test]
fn notice_writes_itself_on_its_panel() {
    use nos_engine::widget::{Align, ElementKind, PanelRoot, WidgetPlugin};
    let mut app = game_app((GamePlugin, WidgetPlugin));
    let fields = [("title", "\"NOTE\""), ("lines", r#"["Keep out.", "", "Please."]"#), ("signed_by", "\"- Me\"")];
    let settings = PlacedWidget { glow: false, ..default() };
    let notice = LevelObjectData::new("Notice", Transform::IDENTITY, ObjectKind::Panel(settings)).with_actor(actor("Notice", &fields));
    let notice = spawn_object(app.world_mut(), &notice);
    run(&mut app, 0.2);
    let (title, _) = element(&mut app, "Title").expect("the notice writes itself");
    assert_eq!(app.world().get::<PanelRoot>(root_of(&app, title)), Some(&PanelRoot(notice)));
    assert_eq!(text_of(&mut app, "Title"), "NOTE");
    assert_eq!(text_of(&mut app, "Body"), "Keep out.\n\nPlease.", "its lines, an empty one a gap");
    assert_eq!(text_of(&mut app, "Signed"), "- Me");
    let (_, signed) = element(&mut app, "Signed").unwrap();
    assert_eq!(signed.layout.align_h, Align::End, "at the right");
    let (_, paper) = element(&mut app, "Paper").unwrap();
    assert!(matches!(paper.kind, ElementKind::Border { edge_width: 2.0, .. }));

    // Not on a panel: nothing made, a warning.
    let elsewhere = LevelObjectData::new("Elsewhere", Transform::IDENTITY, ObjectKind::Empty).with_actor(actor("Notice", &fields));
    spawn_object(app.world_mut(), &elsewhere);
    run(&mut app, 0.1);
    let mut query = app.world_mut().query::<&nos_engine::widget::WidgetElement>();
    assert_eq!(query.iter(app.world()).filter(|e| e.0.name == "Title").count(), 1);
    stop(&mut app);
    assert!(element(&mut app, "Title").is_none(), "gone on stop");
}

/// A Notice given a row of the Apartment's table of notices (a `nos::RowRef` field,
/// Properties offering only tables of NoticeText rows) shows that row's words (the
/// storage room's, as the level's Storage Notice does); with a row the table hasn't,
/// its own.
#[test]
fn notice_shows_its_row_of_the_notices_table() {
    use nos_engine::widget::WidgetPlugin;
    let level = Level::load(&level_path("Apartment")).unwrap();
    let storage = level.objects.iter().find(|o| o.name == "Storage Notice").and_then(|o| o.actor.clone()).expect("the Storage Notice");
    assert_eq!(storage.class, "Notice");
    let words = nos_engine::actor::RowRef::<nos_engine::actor::AnyRow>::read(&storage.fields["words"]).expect("a row of a table");
    assert_eq!((words.table.as_str(), words.row.as_str()), ("Data/Notices.table.ron", "Storage Room"));
    let mut app = game_app((GamePlugin, WidgetPlugin));
    let notice = &app.world().resource::<ActorRegistry>().0["Notice"];
    assert_eq!(notice.rows.get("words").map(String::as_str), Some("NoticeText"), "only tables of its rows' kind");
    assert!(!notice.has("table") && !notice.has("row"), "the two fields it had before are one");
    let settings = PlacedWidget { glow: false, ..default() };
    spawn_object(app.world_mut(), &LevelObjectData::new("Storage Notice", Transform::IDENTITY, ObjectKind::Panel(settings.clone())).with_actor(storage));
    run(&mut app, 0.2);
    assert_eq!(text_of(&mut app, "Title"), "NOTICE");
    assert_eq!(text_of(&mut app, "Body"), "Tenants must not\nenter the storage\nroom after 11 PM.\n\nWhatever you hear.");
    assert_eq!(text_of(&mut app, "Signed"), "- The Management");

    let mut app = game_app((GamePlugin, WidgetPlugin));
    let fields = [("words", r#"{"table": "Notices", "row": "Laundry"}"#), ("title", "\"OWN\"")];
    spawn_object(app.world_mut(), &LevelObjectData::new("Other", Transform::IDENTITY, ObjectKind::Panel(settings)).with_actor(actor("Notice", &fields)));
    run(&mut app, 0.2);
    assert_eq!(text_of(&mut app, "Title"), "OWN", "a row that isn't there: its own words");
}

/// The Apartment's table of notices is its CSV made into a table, as importing it
/// makes it: the spreadsheet and the table say the same.
#[test]
fn the_notices_table_is_its_csv_imported() {
    let app = game_app(GamePlugin);
    let kind = &app.world().resource::<nos_engine::actor::DataRegistry>().0["NoticeText"];
    let table = nos_engine::actor::DataTable::load(&asset_root().join("Data/Notices.table.ron")).unwrap();
    // It keeps the CSV beside it, which the editor's Reimport reads.
    assert_eq!(table.source, "Data/Notices.csv");
    let (imported, problems) = table.reimported(&asset_root(), kind).unwrap();
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(table, imported, "as made from the CSV:\n{}", imported.to_text().unwrap());
    // Exported as CSV, it reads back the same.
    let (again, problems) = nos_engine::actor::DataTable::from_csv(&table.to_csv(&kind.fields), "NoticeText", kind).unwrap();
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(again.rows, table.rows);
    let names: Vec<&str> = table.rows.iter().map(|row| row.name.as_str()).collect();
    assert_eq!(names, ["Storage Room", "Lift"]);
}

#[test]
fn cctv_overlay_gives_its_camera_the_tape_look_and_writing() {
    use nos_engine::{
        cctv::{CctvPlugin, Lens, SecurityCamera},
        widget::{CameraRoot, Change, WidgetPlugin},
    };
    let mut app = game_app((GamePlugin, WidgetPlugin, CctvPlugin));
    let fields = [
        ("text", "\"INTRUDER\""),
        ("look", "\"Shaders/VHS.wgsl\""),
        ("band", "\"Materials/Tape Band.material.ron\""),
        ("noise", "0.3"),
        ("label", "\"CAM 9\""),
        ("start", "\"23:59:59\""),
        ("date", "\"01-01-2000\""),
    ];
    let camera = LevelObjectData::new("Cam", Transform::from_xyz(0.0, 2.0, 0.0), ObjectKind::Camera(SecurityCamera::default()))
        .with_actor(actor("CctvOverlay", &fields));
    let camera = spawn_object(app.world_mut(), &camera);
    run(&mut app, 0.2);
    let (warning, _) = element(&mut app, "Warning").expect("the overlay makes its widget");
    assert_eq!(app.world().get::<CameraRoot>(root_of(&app, warning)), Some(&CameraRoot(camera)));
    assert_eq!(text_of(&mut app, "WarningText"), "INTRUDER");
    assert_eq!(animations_of(&app, warning), [Change::Blink { every: 0.8, shown: 0.6 }]);
    assert_eq!(text_of(&mut app, "Label"), "CAM 9");
    assert_eq!(text_of(&mut app, "RecText"), "REC");
    let (dot, _) = element(&mut app, "RecDot").unwrap();
    assert_eq!(animations_of(&app, dot), [Change::Blink { every: 1.0, shown: 0.6 }], "the red dot blinks");
    assert_eq!(text_of(&mut app, "Clock"), "23:59:59");
    assert_eq!(text_of(&mut app, "Date"), "01-01-2000");
    // The tracking band: a widget material over the whole picture, under the writing.
    let (_, band) = element(&mut app, "Band").expect("its band");
    let nos_engine::widget::ElementKind::Image { path, .. } = &band.kind else { panic!("{:?}", band.kind) };
    assert_eq!(path, "Materials/Tape Band.material.ron");
    assert_eq!(band.layout.anchor, nos_engine::widget::Anchor::Stretch);
    run(&mut app, 1.0);
    assert_eq!(text_of(&mut app, "Clock"), "00:00:00", "the clock runs, round midnight");

    // The tape look is a screen effect on the camera, passed to its lens.
    let effects = app.world().get::<ScreenEffects>(camera).expect("the look is on the camera").clone();
    let look = effects.get("Shaders/VHS.wgsl").expect("its shader");
    assert_eq!(look.weight, 1.0);
    assert_eq!((look.value("noise"), look.value("colour")), (Some(0.3), Some(0.15)), "its fields, set from code");
    let mut lenses = app.world_mut().query_filtered::<&ScreenEffects, With<Lens>>();
    assert_eq!(lenses.single(app.world()).unwrap(), &effects);

    stop(&mut app);
    assert!(element(&mut app, "Warning").is_none(), "gone on stop");
    assert!(app.world().get::<ScreenEffects>(camera).is_none(), "the look too");

    // Without a look or start: no effect, no clock.
    let mut app = game_app((GamePlugin, WidgetPlugin, CctvPlugin));
    let plain = LevelObjectData::new("Cam", Transform::IDENTITY, ObjectKind::Camera(SecurityCamera::default()))
        .with_actor(actor("CctvOverlay", &[("start", "\"\"")]));
    let plain = spawn_object(app.world_mut(), &plain);
    run(&mut app, 0.2);
    assert!(app.world().get::<ScreenEffects>(plain).is_none());
    assert!(element(&mut app, "Clock").is_none() && element(&mut app, "Label").is_some());
    assert!(element(&mut app, "Band").is_none(), "no band unless chosen");
}

#[test]
fn the_apartments_tape_look_has_the_settings_its_classes_set() {
    use nos_engine::render::screen_effect::read_settings;
    let source = std::fs::read_to_string(asset_root().join("Shaders/VHS.wgsl")).unwrap();
    let settings = read_settings(&source).unwrap();
    let names: Vec<&str> = settings.settings.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["scanlines", "noise", "bleed", "wobble", "tracking", "colour", "tint"]);
    assert!(settings.settings.iter().all(|s| !s.tooltip.is_empty()));
    assert_eq!(settings.get("colour").unwrap().default[0], 0.15);
    let tint = settings.get("tint").unwrap();
    assert!(tint.colour && tint.numbers == 3 && tint.default == [1.0, 1.0, 1.0, 0.0], "white: no cast unless set");
}

#[test]
fn the_apartments_shaders_compile_as_screen_effects() {
    use nos_engine::render::screen_effect::check_effect_shader;
    // Checked as the engine checks a shader before drawing it (and again on
    // each save in the editor): one that didn't pass wouldn't be drawn.
    let shaders = asset_root().join("Shaders");
    let app = nos_engine::testing::screen_effect_app();
    let mut checked = 0;
    for entry in std::fs::read_dir(shaders).unwrap().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.ends_with(".wgsl") {
            continue;
        }
        let path = format!("Shaders/{name}");
        let shader = Shader::from_wgsl(std::fs::read_to_string(entry.path()).unwrap(), path.clone());
        let settings = check_effect_shader(&shader, app.world().resource::<Assets<Shader>>());
        assert!(matches!(settings, Ok(Some(_))), "{path}: {settings:?}");
        checked += 1;
    }
    assert!(checked >= 2, "VHS.wgsl and Vignette.wgsl at least");
}

#[test]
fn the_storage_cameras_tape_look_is_its_own_post_process_material() {
    use nos_engine::cctv::{CctvPlugin, Lens};
    let level = Level::load(&level_path("Apartment")).unwrap();
    let camera = level.objects.iter().find(|o| o.name == "Storage Camera").expect("the Storage Camera");
    let ObjectKind::Camera(settings) = &camera.kind else { panic!("{:?}", camera.kind) };
    let shaders: Vec<(&str, f32)> = settings.effects.iter().map(|e| (e.shader.as_str(), e.weight)).collect();
    assert_eq!(shaders, [("Shaders/VHS.wgsl", 1.0)], "saved in the level");
    let tint = settings.effects[0].vector("tint").expect("its colour cast, set in Details");
    assert!(tint[1] > tint[0] && tint[1] > tint[2], "a security camera's green: {tint:?}");
    let overlay = camera.actor.as_ref().expect("its CctvOverlay");
    assert!(!overlay.fields.contains_key("look"), "its writing only: the look isn't put on again from code");
    let overlay_fields = overlay.fields.clone();

    // On the camera and its lens (what a TV shows, in the editor too), and after play.
    let mut app = game_app((GamePlugin, nos_engine::widget::WidgetPlugin, CctvPlugin));
    let camera = spawn_object(app.world_mut(), camera);
    app.update();
    app.update();
    let on_lens = |app: &mut App| {
        let mut lenses = app.world_mut().query_filtered::<&ScreenEffects, With<Lens>>();
        lenses.single(app.world()).ok().map(|e| e.0.iter().map(|e| e.shader.clone()).collect::<Vec<_>>())
    };
    assert_eq!(on_lens(&mut app).unwrap(), ["Shaders/VHS.wgsl"]);
    run(&mut app, 0.2);
    assert_eq!(on_lens(&mut app).unwrap(), ["Shaders/VHS.wgsl"], "while playing");
    assert_eq!(text_of(&mut app, "Label"), "CAM 2  STORAGE");
    stop(&mut app);
    app.update();
    assert_eq!(app.world().get::<ScreenEffects>(camera).unwrap().0.len(), 1, "still the camera's after play");

    // CctvOverlay's look, for one from code, is picked as a shader in Details.
    let registry = app.world().resource::<ActorRegistry>();
    assert_eq!(registry.0["CctvOverlay"].info("look").asset, Some(AssetKind::Shader));
    // Its tracking band, a widget material, picked as a material.
    assert_eq!(registry.0["CctvOverlay"].info("band").asset, Some(AssetKind::Material));
    assert!(overlay_fields.contains_key("band"), "the storage camera's band, set in the level");
}

/// The Apartment's PS2 colour (16-bit, dithered) is its own, in an Effect Volume
/// set to Everywhere, as Unreal 5 has the look in post-process volumes: the same
/// as the engine's own, so it looks as before, under the rooms' volumes.
#[test]
fn the_apartments_colour_levels_are_an_effect_volume_everywhere() {
    use nos_engine::render::{
        picture::final_picture,
        post_process_volume::{level_colour_levels, PostProcessVolume},
    };
    let level = Level::load(&level_path("Apartment")).unwrap();
    let object = level.objects.iter().find(|o| o.name == "Effect Volume: Everywhere").expect("the whole Apartment's volume");
    let ObjectKind::PostProcessVolume(everywhere) = &object.kind else { panic!("{:?}", object.kind) };
    assert!(everywhere.unbound && everywhere.enabled, "{everywhere:?}");
    assert_eq!((everywhere.picture.color_levels, everywhere.picture.dither), (Some(31.0), Some(true)));
    let volumes: Vec<&PostProcessVolume> = level.objects.iter().filter_map(|o| match &o.kind {
        ObjectKind::PostProcessVolume(volume) => Some(volume),
        _ => None,
    }).collect();
    assert_eq!(volumes.len(), 3, "the storage room's, the living room's and this");
    assert!(volumes.iter().all(|v| std::ptr::eq(*v, everywhere) || v.priority > everywhere.priority), "under the rooms'");
    assert_eq!(level_colour_levels(volumes.iter().copied()), Some((31.0, true)));
    let env = nos_engine::render::world_light::environment_of(&level);
    assert_eq!((env.color_levels, env.dither), (31.0, true));
    // Nothing of the picture left in Level Settings, and nothing made as it loads.
    let text = std::fs::read_to_string(level_path("Apartment")).unwrap();
    assert!(text.contains("environment: ()"), "Level Settings without a picture");
    assert_eq!(level.objects.iter().filter(|o| o.name == "Effect Volume").count(), 0);
    // It changes nothing else of the picture: the engine's own, the rooms' over it.
    let shown = final_picture([(everywhere, 1.0)], &Default::default(), false);
    assert_eq!(shown, nos_engine::render::picture::Picture::default());
}

#[test]
fn the_storage_room_has_its_own_post_process_volume() {
    use nos_engine::{
        material::{Found, MaterialAsset, MaterialKind},
        render::{
            post_process_volume::{final_effects, PostProcessVolume},
            screen_effect::read_settings,
        },
    };
    let level = Level::load(&level_path("Apartment")).unwrap();
    let object = level.objects.iter().find(|o| o.name == "Effect Volume: Storage").expect("the storage room's volume");
    let ObjectKind::PostProcessVolume(volume) = &object.kind else { panic!("{:?}", object.kind) };
    let shaders: Vec<(&str, f32)> = volume.effects.iter().map(|e| (e.shader.as_str(), e.weight)).collect();
    assert_eq!(shaders, [("Materials/Storage Vignette.material.ron", 0.6)], "subtle: a low weight");
    assert!(volume.enabled && !volume.unbound && volume.blend_radius > 0.0, "{volume:?}");
    assert_eq!(volume.priority, PostProcessVolume::default().priority);

    // A screen effect material, made from blocks: its parameters are its settings, each
    // with its tooltip.
    let find = |at: &str| MaterialAsset::load(&asset_root().join(at)).map_or(Found::Missing, Found::Read);
    let material = MaterialAsset::load(&asset_root().join(&volume.effects[0].shader)).unwrap();
    assert_eq!(material.kind, MaterialKind::ScreenEffect);
    let drawn = material.resolve(&volume.effects[0].shader, find).unwrap().material;
    let compiled = drawn.compiled_graph().unwrap();
    assert!(compiled.is_usable(), "{:?}", compiled.mistakes);
    let source = compiled.screen_effect_source();
    let settings = read_settings(&source).unwrap();
    let names: Vec<&str> = settings.settings.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["desaturate", "edge_colour", "strength"], "by name");
    assert!(settings.settings.iter().all(|s| !s.tooltip.is_empty()));
    assert!(settings.get("Edge Colour").unwrap().colour, "picked with a swatch in Details");
    assert_eq!(settings.get("strength").unwrap().default, [0.5, 0.0, 0.0, 0.0]);
    // Its edges breathe a little, as the neon strip buzzes: the same block group.
    assert!(source.contains("nos_noise") && source.contains("screen_info.time"), "{source}");
    // The room's edges go a cold dark blue, set in Details (a colour as the picker shows it).
    let edge = volume.effects[0].vector("edge_colour").expect("set in the level");
    assert!(edge[2] > edge[0] && edge[2] < 0.2, "{edge:?}");

    // In the room (where the Storage Camera is) it's drawn; in the living room, not.
    let place = GlobalTransform::from(Transform::from(&object.transform));
    let drawn = |at: Vec3| final_effects([(volume, volume.weight_at(&place, at))], &[], |_, _| None);
    let camera = level.objects.iter().find(|o| o.name == "Storage Camera").expect("the Storage Camera");
    let in_room = Vec3::from(camera.transform.translation);
    assert_eq!(drawn(in_room).iter().map(|e| e.weight).collect::<Vec<_>>(), [0.6]);
    let player = level.objects.iter().find(|o| o.name == "Player").expect("the player");
    assert!(drawn(Vec3::from(player.transform.translation)).is_empty(), "not where the player starts");
}

#[test]
fn stalker_only_moves_unseen() {
    let at = |z| Transform::from_xyz(0.0, 0.0, z);
    let stalker = |z| stalker_object(at(z), &[]);
    // In plain view.
    let mut seen = app(&[floor(), player(Vec3::ZERO), stalker(-8.0)]);
    run(&mut seen, 1.5);
    assert!((position(&mut seen, "Stalker").z + 8.0).abs() < 0.2);

    // Behind the player's back.
    let mut behind = app(&[floor(), player(Vec3::ZERO), stalker(8.0)]);
    run(&mut behind, 1.0);
    let z = position(&mut behind, "Stalker").z;
    assert!(z > 3.0 && z < 6.0, "{z}");

    // In front, but hidden by a wall.
    let wall = solid(Shape::Cuboid { size: [3.0, 3.0, 0.2] }, Transform::from_xyz(0.0, 1.5, -4.0));
    let mut hidden = app(&[floor(), wall, player(Vec3::ZERO), stalker(-8.0)]);
    run(&mut hidden, 1.0);
    assert!(position(&mut hidden, "Stalker").z > -6.0);
}

#[test]
fn stalker_freezes_when_turned_to_and_goes_on_after() {
    let stalker = stalker_object(Transform::from_xyz(0.0, 0.0, 10.0), &[]);
    let mut app = app(&[floor(), player(Vec3::ZERO), stalker]);
    let turn = |app: &mut App, yaw: f32| {
        let mut players = app.world_mut().query_filtered::<&mut Pawn, With<PlayerController>>();
        players.single_mut(app.world_mut()).unwrap().yaw = yaw;
    };
    run(&mut app, 0.5);
    let coming = position(&mut app, "Stalker").z;
    assert!(coming < 9.5, "on its way: {coming}");
    // Look behind: nav.stop() ends its move.
    turn(&mut app, std::f32::consts::PI);
    run(&mut app, 0.2);
    let frozen = position(&mut app, "Stalker").z;
    run(&mut app, 0.5);
    assert!((position(&mut app, "Stalker").z - frozen).abs() < 0.01, "stands still while seen");
    // Look away again: its C++ on_move_done(Stopped) cleared `moving_to`, so it
    // starts a new move (Stalker.cpp sets nothing else when it stops).
    turn(&mut app, 0.0);
    run(&mut app, 0.5);
    let z = position(&mut app, "Stalker").z;
    assert!(z < frozen - 0.5, "comes on again: {frozen} -> {z}");
}

/// In Navigation Bounds the Stalker walks round a wall in its way to the player
/// behind it (`nav.move_to_object` follows the mesh's path); without, it goes straight
/// at them and the wall holds it.
#[test]
fn stalker_walks_round_what_is_in_its_way() {
    // From x -3 to 3, between the player and the Stalker behind their back.
    let wall = || solid(Shape::Cuboid { size: [6.0, 2.0, 0.4] }, Transform::from_xyz(0.0, 1.0, 4.0));
    let mut round = app(&[floor(), wall(), navigation_bounds(), player(Vec3::ZERO), stalker_at(8.0, &[])]);
    let (mut widest, mut near) = (0.0f32, f32::MAX);
    for _ in 0..60 {
        run(&mut round, 0.1);
        widest = widest.max(position(&mut round, "Stalker").x.abs());
        // (Once it catches them it's put back in its place: the closest it came.)
        near = near.min(position(&mut round, "Stalker").distance(position(&mut round, "Player")));
    }
    assert!(widest > 3.0 && near < 1.3, "round the wall's end ({widest} m out) to the player ({near} m away)");

    let mut straight = app(&[floor(), wall(), player(Vec3::ZERO), stalker_at(8.0, &[])]);
    run(&mut straight, 6.0);
    let at = position(&mut straight, "Stalker");
    assert!(at.z > 4.4 && at.x.abs() < 0.5, "held by the wall: {at}");
}

/// A door the player opens with E makes a noise (Door.cpp's `hearing.emit`, here as
/// loud as a running step): the Stalker asleep 8 m away, hearing 10 m, hears it, wakes and goes to where it heard it (Stalker.cpp's
/// `on_noise_heard`), though it hasn't noticed the player (`notice_distance` 1.5 m),
/// until it comes into their view;
/// with a wall between, it's beyond what it hears through walls (a quarter), and it
/// sleeps on.
#[test]
fn stalker_wakes_to_a_door_and_goes_to_where_it_heard_it() {
    let sleeper = || stalker_at_x(8.0, -2.0, &[("asleep", "true"), ("notice_distance", "1.5"), ("hearing_range", "10.0")]);
    let loud = [("noise_loudness", "1.0")];
    let open_door = |app: &mut App| {
        tap(app, KeyCode::KeyE);
        run(app, 0.5);
        let door = object_named(app, "Door");
        assert!(app.world().get::<nos_engine::level::Tags>(door).unwrap().0.iter().any(|t| t == "Open"), "opened");
    };
    let mut heard = app(&[floor(), hands(), door(&loud), player(Vec3::ZERO), sleeper()]);
    run(&mut heard, 0.5);
    assert!((position(&mut heard, "Stalker").x - 8.0).abs() < 0.05, "asleep");
    open_door(&mut heard);
    run(&mut heard, 3.0);
    let at = position(&mut heard, "Stalker");
    assert!(at.x < 3.0 && (at.z + 2.0).abs() < 0.5, "came toward the door, until the player could see it: {at}");

    // A wall across, 4 m from it: a quarter of its 10 m reaches no further.
    let wall = solid(Shape::Cuboid { size: [0.2, 3.0, 12.0] }, Transform::from_xyz(4.0, 1.5, -2.0));
    let mut walled = app(&[floor(), wall, hands(), door(&loud), player(Vec3::ZERO), sleeper()]);
    open_door(&mut walled);
    run(&mut walled, 2.0);
    assert!((position(&mut walled, "Stalker").x - 8.0).abs() < 0.05, "slept on");

    // Nor without a door's noise.
    let mut quiet = app(&[floor(), hands(), door(&[("noise_loudness", "0.0")]), player(Vec3::ZERO), sleeper()]);
    open_door(&mut quiet);
    run(&mut quiet, 2.0);
    assert!((position(&mut quiet, "Stalker").x - 8.0).abs() < 0.05, "a silent door");
}

/// The player's steps make noise (PlayerCharacter.cpp's `hearing.emit`): walking
/// away from the Stalker asleep behind them it sleeps on, running it wakes and comes.
#[test]
fn stalker_wakes_to_the_player_running_not_walking() {
    let sleeper = stalker_at(8.0, &[("asleep", "true"), ("hearing_range", "20.0")]);
    let mut steps = app(&[floor(), player(Vec3::ZERO), sleeper]);
    walk(&mut steps, 1.0);
    run(&mut steps, 0.5);
    assert!((position(&mut steps, "Stalker").z - 8.0).abs() < 0.05, "a walking step is quiet: 0.3 of 20 m");
    key(&mut steps, KeyCode::ShiftLeft, ButtonState::Pressed);
    walk(&mut steps, 1.0);
    key(&mut steps, KeyCode::ShiftLeft, ButtonState::Released);
    run(&mut steps, 1.0);
    let z = position(&mut steps, "Stalker").z;
    assert!(z < 7.0, "woken by a running step, it comes: {z}");
}

/// What tags it has now.
fn tags_of(app: &mut App, name: &str) -> Vec<String> {
    let object = object_named(app, name);
    app.world().get::<nos_engine::level::Tags>(object).map(|t| t.0.clone()).unwrap_or_default()
}

/// The Stalker's tags (Stalker.cpp), which the music goes by: none asleep, "Awake"
/// once woken, and "Chasing" while it goes for the player, not while it's seen.
#[test]
fn stalker_tags_say_whether_it_is_awake_and_chasing() {
    let sleeper = stalker_at(8.0, &[("asleep", "true"), ("hearing_range", "20.0")]);
    let mut app = app(&[floor(), player(Vec3::ZERO), sleeper]);
    run(&mut app, 0.5);
    assert!(tags_of(&mut app, "Stalker").is_empty(), "asleep");
    key(&mut app, KeyCode::ShiftLeft, ButtonState::Pressed);
    walk(&mut app, 1.0);
    key(&mut app, KeyCode::ShiftLeft, ButtonState::Released);
    run(&mut app, 0.3);
    assert_eq!(tags_of(&mut app, "Stalker"), ["Awake", "Chasing"], "woken by a running step, it comes");
    turn(&mut app, std::f32::consts::PI);
    run(&mut app, 0.3);
    assert_eq!(tags_of(&mut app, "Stalker"), ["Awake"], "seen, it stands");
}

const CALM: &str = "Sounds/Music/apartment_calm.wav";
const TENSE: &str = "Sounds/Music/apartment_tense.wav";
const CHASE: &str = "Sounds/Music/apartment_chase.wav";
const STINGER: &str = "Sounds/Music/stinger_wake.wav";

/// The Music class with the Apartment's layers and stinger, as the level has them.
fn music(fields: &[(&str, &str)]) -> LevelObjectData {
    let quoted = |file: &str| format!("\"{file}\"");
    let files = [("calm_layer", quoted(CALM)), ("tense_layer", quoted(TENSE)), ("chase_layer", quoted(CHASE)), ("stinger", quoted(STINGER))];
    let mut all: Vec<(&str, &str)> = files.iter().map(|(field, file)| (*field, file.as_str())).collect();
    all.extend_from_slice(fields);
    LevelObjectData::new("Music", Transform::IDENTITY, ObjectKind::Empty).with_actor(actor("Music", &all))
}

/// Each of the music's files that plays: the volume game code turned it to, and where
/// it is in its file.
fn playing(app: &mut App) -> std::collections::HashMap<String, (f32, f32)> {
    let mut voices = app.world_mut().query::<&nos_engine::sound::Voice>();
    voices.iter(app.world()).map(|v| (v.sound().to_owned(), (v.volume(), v.time()))).collect()
}

fn volumes(app: &mut App) -> [f32; 3] {
    let now = playing(app);
    [CALM, TENSE, CHASE].map(|layer| now.get(layer).map_or(-1.0, |v| v.0))
}

fn set_tag(app: &mut App, name: &str, tag: &str, on: bool) {
    let object = object_named(app, name);
    let mut tags = app.world_mut().get_mut::<nos_engine::level::Tags>(object).unwrap();
    tags.0.retain(|t| t != tag);
    if on {
        tags.0.push(tag.to_owned());
    }
}

/// The Apartment's music (Music.cpp) goes by tags: calm, then tense with a stinger
/// that ducks it as something is tagged Awake, chase while something is tagged Chasing
/// and a moment after, and calm again; each change on a beat of its layers, which go
/// round in step all along.
#[test]
fn the_music_goes_tense_with_a_stinger_and_chases_by_tags() {
    let thing = LevelObjectData { tags: vec!["Thing".into()], ..LevelObjectData::new("Thing", Transform::IDENTITY, ObjectKind::Empty) };
    let mut app = app(&[thing, music(&[("chase_hold", "1.0")])]);
    run(&mut app, 1.0);
    assert_eq!(volumes(&mut app), [1.0, 0.0, 0.0], "calm, the others silent: {:?}", playing(&mut app));
    let in_step = |app: &mut App| {
        let now = playing(app);
        let times: Vec<f32> = [CALM, TENSE, CHASE].iter().map(|layer| now[*layer].1).collect();
        assert!(times.iter().all(|t| (t - times[0]).abs() < 0.05), "in step: {times:?}");
        times[0]
    };
    assert!(in_step(&mut app) > 0.5);
    assert!(!playing(&mut app).contains_key(STINGER), "no stinger yet");

    // Awake: the stinger at once, the layers ducked under it; tense on the next beat.
    set_tag(&mut app, "Thing", "Awake", true);
    run(&mut app, 0.15);
    assert!(playing(&mut app).contains_key(STINGER), "the stinger");
    let mut switched_at = None;
    for _ in 0..120 {
        app.update();
        let [calm, tense, _] = volumes(&mut app);
        assert!(calm <= 0.3 + 1e-4 && tense <= 0.3 + 1e-4, "ducked while it plays: {calm} {tense}");
        if tense > 0.0 && switched_at.is_none() {
            switched_at = Some(in_step(&mut app));
        }
    }
    let at = switched_at.expect("tense within two seconds");
    assert!(at % 1.0 < 0.1, "on a beat: {at}");
    run(&mut app, 3.5); // the stinger's over, the layers come back
    assert!(!playing(&mut app).contains_key(STINGER));
    assert_eq!(volumes(&mut app), [0.0, 1.0, 0.0], "tense");

    // Chasing: chase, and still for its second after.
    set_tag(&mut app, "Thing", "Chasing", true);
    run(&mut app, 1.5);
    assert_eq!(volumes(&mut app), [0.0, 0.0, 1.0], "chase");
    set_tag(&mut app, "Thing", "Chasing", false);
    run(&mut app, 0.8);
    assert_eq!(volumes(&mut app), [0.0, 0.0, 1.0], "held a moment");
    run(&mut app, 3.5);
    assert_eq!(volumes(&mut app), [0.0, 1.0, 0.0], "tense again");
    set_tag(&mut app, "Thing", "Awake", false);
    run(&mut app, 3.5);
    assert_eq!(volumes(&mut app), [1.0, 0.0, 0.0], "calm again");
    in_step(&mut app);
}

fn stalker_at_x(x: f32, z: f32, fields: &[(&str, &str)]) -> LevelObjectData {
    stalker_object(Transform::from_xyz(x, 0.0, z), fields)
}

/// A Stalker (Stalker.cpp) on a stand-in, with the class's `fields`, and its
/// Perception (Properties > Perception) as the class's own fields gave it before
/// it went by what it perceives: it notices the player all round within
/// "notice_distance" (15 m unless given), walls or not, and hears as far as
/// "hearing_range" (6 m), a quarter of that through walls. The tests of how it
/// moves and is seen keep that; those of how it sees give it their own.
fn stalker_object(transform: Transform, fields: &[(&str, &str)]) -> LevelObjectData {
    use nos_engine::actor::{HearingSense, Perception, SightSense};
    let number = |name: &str, default: f32| fields.iter().find(|(n, _)| *n == name).map_or(default, |(_, v)| v.parse().unwrap());
    let own: Vec<(&str, &str)> = fields.iter().copied().filter(|(n, _)| *n != "notice_distance" && *n != "hearing_range").collect();
    let distance = number("notice_distance", 15.0);
    let mut object = LevelObjectData::new("Stalker", transform, ObjectKind::Mannequin).with_actor(actor("Stalker", &own));
    object.perception = Perception {
        sight: Some(SightSense { distance, lose_distance: distance, angle: 180.0, line_of_sight: false, ..Default::default() }),
        hearing: Some(HearingSense { range: number("hearing_range", 6.0), through_walls: 0.25, ..Default::default() }),
    };
    object
}

/// The Apartment as saved: play starts with the navigation mesh kept beside it
/// (`Apartment.navmesh`, written by the editor as the level is saved: if this fails
/// after the level changed, open the level in the editor and save it), and its
/// Stalker, woken as the player comes into the storage room, comes for them there
/// and sends them back to where they started.
#[test]
fn apartment_plays_with_its_navigation_mesh_and_the_stalker_comes_for_the_player() {
    let mut app = game_app((GamePlugin, nos_engine::level::LevelPlugin));
    app.world_mut().spawn(player_camera());
    app.init_asset::<bevy::gltf::Gltf>().init_resource::<nos_engine::bake::BakeCountdown>();
    app.world_mut().send_event(nos_engine::level::LevelCommand::Load(level_path("Apartment")));
    app.update();
    until_loaded(&mut app);
    let kept = app.world().resource::<nos_engine::nav::Navigation>().shown();
    assert!(kept.is_some_and(|mesh| mesh.polygon_count() > 10), "ready as play starts, not built again");
    // Its intro skipped, as a player would.
    tap(&mut app, KeyCode::Space);
    run(&mut app, 0.5);
    let start = position(&mut app, "Player");
    let door = position(&mut app, "Storage Door");
    assert_eq!(volumes(&mut app), [1.0, 0.0, 0.0], "its music, calm");

    // In the storage room by its door, looking at it: the Stalker is behind them,
    // woken a moment later.
    let player = object_named(&mut app, "Player");
    app.world_mut().get_mut::<Transform>(player).unwrap().translation = Vec3::new(2.2, 0.0, -3.0);
    turn(&mut app, std::f32::consts::FRAC_PI_2);
    run(&mut app, 1.0);
    tap(&mut app, KeyCode::KeyE);
    run(&mut app, 1.0);
    assert!(position(&mut app, "Storage Door").distance(door) > 0.3, "opened");
    // Out of the room (the doors don't affect navigation, set so in the level:
    // there's a way through them, shut or open), then into the living room behind
    // the breakfast bar, looking away: the straight way there is through the bar.
    walk(&mut app, 1.2);
    let out = position(&mut app, "Player");
    assert!(out.x < 0.8, "out of the storage room: {out}");
    app.world_mut().get_mut::<Transform>(player).unwrap().translation = Vec3::new(-4.5, 0.0, -0.4);
    turn(&mut app, std::f32::consts::PI);
    // (Woken as they came in, it may be playing already.)
    let (mut followed, mut caught, mut stung, mut chased) = (false, false, playing(&mut app).contains_key(STINGER), false);
    for _ in 0..150 {
        run(&mut app, 0.1);
        stung |= playing(&mut app).contains_key(STINGER);
        chased |= volumes(&mut app)[2] > 0.0;
        followed |= position(&mut app, "Stalker").x < 0.5;
        if position(&mut app, "Player").distance(start) < 0.3 {
            caught = true;
            break;
        }
    }
    assert!(followed, "it came out of the storage room after them: {}", position(&mut app, "Stalker"));
    assert!(caught, "and round the breakfast bar to them, and sent them back");
    assert!(stung && chased, "the music's stinger as it woke, and the chase");
}

fn stalker_at(z: f32, fields: &[(&str, &str)]) -> LevelObjectData {
    stalker_object(Transform::from_xyz(0.0, 0.0, z), fields)
}

fn turn(app: &mut App, yaw: f32) {
    let mut players = app.world_mut().query_filtered::<&mut Pawn, With<PlayerController>>();
    players.single_mut(app.world_mut()).unwrap().yaw = yaw;
}

/// Like `app`, with a second camera that sees what's at `looks_at` all the
/// time, as the Apartment's Storage Camera does: its picture is drawn whenever
/// a screen shows it, watched or not.
fn app_with_camera(objects: &[LevelObjectData], camera_at: Vec3, looks_at: Vec3) -> App {
    let mut app = game_app(GamePlugin);
    app.world_mut().spawn(player_camera());
    let lens = PerspectiveProjection { fov: 70f32.to_radians(), near: 0.1, far: 80.0, ..default() };
    app.world_mut().spawn((
        Name::new("Security Camera"),
        Camera3d::default(),
        Projection::from(lens),
        Transform::from_translation(camera_at).looking_at(looks_at, Vec3::Y),
    ));
    for object in objects {
        spawn_object(app.world_mut(), object);
    }
    run(&mut app, 0.3);
    app
}

#[test]
fn stalker_isnt_frozen_by_a_camera_nobody_watches() {
    // Behind the player, in another camera's picture the whole time.
    let objects = [floor(), player(Vec3::ZERO), stalker_at(8.0, &[])];
    let mut app = app_with_camera(&objects, Vec3::new(0.0, 2.0, 14.0), Vec3::new(0.0, 1.0, 8.0));
    run(&mut app, 1.0);
    let z = position(&mut app, "Stalker").z;
    assert!(z > 3.0 && z < 6.0, "comes on as if the camera weren't there: {z}");
}

#[test]
fn stalker_is_seen_on_the_screen_the_player_looks_at() {
    let mut monitor = solid(Shape::Cuboid { size: [1.0, 0.6, 0.1] }, Transform::from_xyz(0.0, 1.5, -3.0));
    monitor.name = "Monitor".into();
    let lens = LevelObjectData::new("Lens", Transform::from_xyz(0.0, 2.0, 14.0), ObjectKind::Empty);
    let stalker = stalker_at(8.0, &[("watched_on", "\"Monitor\""), ("watched_by", "\"Lens\"")]);
    let objects = [floor(), monitor, lens, player(Vec3::ZERO), stalker];
    let mut app = app_with_camera(&objects, Vec3::new(0.0, 2.0, 14.0), Vec3::new(0.0, 1.0, 8.0));
    // Behind the player, but on the screen in front of them.
    run(&mut app, 0.6);
    let z = position(&mut app, "Stalker").z;
    assert!((z - 8.0).abs() < 0.2, "stands still while watched on the screen: {z}");
    // Looking aside, at neither the screen nor the Stalker: it comes on.
    turn(&mut app, std::f32::consts::FRAC_PI_2);
    run(&mut app, 1.0);
    let z = position(&mut app, "Stalker").z;
    assert!(z < 6.5, "comes on once the screen is out of view: {z}");
}

#[test]
fn stalker_catches_a_player_who_walks_into_it_looking() {
    let mut app = app(&[floor(), player(Vec3::ZERO), stalker_at(-3.0, &[])]);
    // Walks straight at it, looking at it all the way: it stands still, and
    // touching it still sends the player back to the start.
    key(&mut app, KeyCode::KeyW, ButtonState::Pressed);
    let (mut closest, mut sent_back) = (0.0f32, false);
    for _ in 0..80 {
        run(&mut app, 0.05);
        let z = position(&mut app, "Player").z;
        closest = closest.min(z);
        if closest < -1.5 && z > -0.5 {
            sent_back = true;
            break;
        }
    }
    key(&mut app, KeyCode::KeyW, ButtonState::Released);
    assert!(sent_back, "never sent back; came as close as z = {closest}");
    // At once, where it touched (0.8 m, at z = -2.2): not after sliding round
    // its side, out of view, as it did when looked-at meant it never caught.
    assert!(closest > -2.3, "caught only after sliding past it, at z = {closest}");
    let z = position(&mut app, "Stalker").z;
    assert!((z + 3.0).abs() < 0.2, "it didn't move while looked at: {z}");
}

/// A Stalker that sees only in its view cone (Properties > Perception > Sight,
/// 60 degrees either way, walls in the way), not standing still when looked at.
fn hunter(z: f32, fields: &[(&str, &str)]) -> LevelObjectData {
    use nos_engine::actor::{HearingSense, Perception, SightSense};
    let mut all = vec![("moves_only_unseen", "false")];
    all.extend_from_slice(fields);
    let mut object = LevelObjectData::new("Stalker", Transform::from_xyz(0.0, 0.0, z), ObjectKind::Mannequin).with_actor(actor("Stalker", &all));
    object.perception = Perception { sight: Some(SightSense::default()), hearing: Some(HearingSense { range: 12.0, ..Default::default() }) };
    object
}

/// It goes by what it perceives (Stalker.cpp's on_perception_changed): the player
/// behind it isn't seen, and it stands; their running steps are heard, it goes
/// there, sees them and comes for them.
#[test]
fn stalker_sees_only_ahead_and_goes_to_what_it_hears() {
    // 8 m beyond the player, facing away from them (-Z, as placed).
    let mut app = app(&[floor(), player(Vec3::ZERO), hunter(-8.0, &[])]);
    run(&mut app, 1.0);
    assert!((position(&mut app, "Stalker").z + 8.0).abs() < 0.05, "the player behind it, unseen");
    assert_eq!(tags_of(&mut app, "Stalker"), ["Awake"]);
    // Running away from it, a step's noise.
    turn(&mut app, std::f32::consts::PI);
    key(&mut app, KeyCode::ShiftLeft, ButtonState::Pressed);
    walk(&mut app, 0.6);
    key(&mut app, KeyCode::ShiftLeft, ButtonState::Released);
    let (mut chased, mut caught) = (false, false);
    for _ in 0..60 {
        run(&mut app, 0.1);
        chased |= tags_of(&mut app, "Stalker").iter().any(|t| t == "Chasing");
        caught |= object_named_has(&mut app, "CaughtFade");
        if caught {
            break;
        }
    }
    assert!(chased && caught, "heard, it turned, saw them and caught them: chased {chased}, caught {caught}");
}

/// Whether a widget element called `name` is on screen.
fn object_named_has(app: &mut App, name: &str) -> bool {
    use nos_engine::widget::WidgetElement;
    let mut query = app.world_mut().query::<&WidgetElement>();
    query.iter(app.world()).any(|e| e.0.name == name)
}

/// Out of its sight, it goes to where it saw the player last and searches round
/// there (nav.random_point), then goes back to where it began.
#[test]
fn stalker_searches_where_it_lost_the_player_then_goes_back() {
    let wall = solid(Shape::Cuboid { size: [0.4, 3.0, 12.0] }, Transform::from_xyz(4.0, 1.5, -2.0));
    let fields = [("search_time", "3.0"), ("search_radius", "2.0")];
    let mut app = app(&[floor(), wall, navigation_bounds(), player(Vec3::new(0.0, 0.0, -2.0)), hunter(6.0, &fields)]);
    run(&mut app, 0.4);
    assert!(tags_of(&mut app, "Stalker").iter().any(|t| t == "Chasing"), "it sees them ahead and comes");
    // Behind the wall, far out of its sight.
    let player = object_named(&mut app, "Player");
    nos_engine::teleport::teleport(app.world_mut(), player, Transform::from_xyz(8.0, 0.0, -6.0), false);
    let lost_at = Vec3::new(0.0, 0.0, -2.0);
    run(&mut app, 0.2);
    assert_eq!(tags_of(&mut app, "Stalker"), ["Awake"], "lost them");
    let (mut reached, mut wandered) = (false, false);
    for _ in 0..40 {
        run(&mut app, 0.1);
        let at = position(&mut app, "Stalker").with_y(0.0);
        reached |= at.distance(lost_at) < 1.0;
        wandered |= reached && at.distance(lost_at) > 0.8;
        assert!(at.distance(lost_at) < 8.0, "on its way there or searching round it: {at}");
    }
    assert!(reached && wandered, "went to where it saw them and searched about: {reached} {wandered}");
    run(&mut app, 6.0);
    let home = position(&mut app, "Stalker").with_y(0.0);
    assert!(home.distance(Vec3::new(0.0, 0.0, 6.0)) < 0.6, "back where it began: {home}");
}

/// A wall across z -2 with a Door in a doorway 1.4 m wide in its middle (with
/// `fields`), left out of the navigation mesh and set as a Navigation Link, as the
/// Apartment's (wide enough for the mesh kept 0.4 m from walls).
fn wall_with_door(fields: &[(&str, &str)]) -> Vec<LevelObjectData> {
    let mut all = vec![("hinge", "0.7")];
    all.extend_from_slice(fields);
    let mut door = door(&all);
    door.kind = solid(Shape::Cuboid { size: [1.4, 2.2, 0.1] }, Transform::IDENTITY).kind;
    door.affects_navigation = false;
    door.navigation_link = true;
    let side = |x: f32| solid(Shape::Cuboid { size: [9.3, 3.0, 0.2] }, Transform::from_xyz(x, 1.5, -2.0));
    vec![side(-5.35), side(5.35), door]
}

/// Chasing the player through a shut door (Stalker.cpp's on_move_reached_link):
/// it stops at it, sends it "open", waits, goes through once it's open (away from
/// it) and catches them.
#[test]
fn stalker_opens_a_shut_door_on_its_way() {
    let mut objects = vec![floor(), navigation_bounds(), player(Vec3::new(0.0, 0.0, 2.0)), stalker_at(-6.0, &[("moves_only_unseen", "false")])];
    objects.extend(wall_with_door(&[]));
    let mut app = app(&objects);
    let shut = position(&mut app, "Door");
    let (mut waited, mut opened, mut through, mut caught) = (false, false, false, false);
    for _ in 0..100 {
        run(&mut app, 0.1);
        let door = position(&mut app, "Door");
        let stalker = position(&mut app, "Stalker");
        // At the door, still shut or swinging: it stands this side.
        waited |= !opened && stalker.z > -3.2 && stalker.z < -2.3;
        if !opened && door.distance(shut) > 0.3 {
            opened = true;
            assert!(door.z > shut.z, "swung away from it, toward the player: {door}");
        }
        assert!(opened || stalker.z < -2.2, "not through before it's open: {stalker}");
        through |= stalker.z > -1.5;
        caught |= object_named_has(&mut app, "CaughtFade");
        if caught {
            break;
        }
    }
    assert!(waited && opened && through && caught, "waited {waited}, opened {opened}, through {through}, caught {caught}");
}

/// A locked door on its way it doesn't open: it searches its own side of it.
#[test]
fn stalker_doesnt_open_a_locked_door_and_searches_instead() {
    let fields = [("moves_only_unseen", "false"), ("search_radius", "2.0")];
    let mut objects = vec![floor(), navigation_bounds(), player(Vec3::new(0.0, 0.0, 2.0)), stalker_at(-6.0, &fields)];
    objects.extend(wall_with_door(&[("locked", "true")]));
    let mut app = app(&objects);
    let shut = position(&mut app, "Door");
    let mut came = false;
    for _ in 0..80 {
        run(&mut app, 0.1);
        let stalker = position(&mut app, "Stalker");
        came |= stalker.z > -3.5;
        assert!(stalker.z < -2.2, "this side: {stalker}");
    }
    assert!(came, "it came to the door");
    assert!(position(&mut app, "Door").distance(shut) < 0.01, "still shut");
    assert!(!object_named_has(&mut app, "CaughtFade"));
    assert_eq!(tags_of(&mut app, "Stalker"), ["Awake"], "searching, not chasing");
}

/// The Apartment as saved, its Stalker awake and seeing the player through walls:
/// from the storage room it opens the shut storage door on its way to them.
#[test]
fn apartment_stalker_opens_the_storage_door_on_its_way() {
    use nos_engine::actor::{Perception, SightSense};
    let mut level = Level::load(&level_path("Apartment")).unwrap();
    for object in &mut level.objects {
        if object.name == "Player" {
            object.transform = (&Transform::from_xyz(-4.5, 0.0, -0.4)).into();
        }
        if object.name == "Stalker" {
            let actor = object.actor.as_mut().unwrap();
            actor.set("asleep", "false").unwrap();
            actor.set("moves_only_unseen", "false").unwrap();
            let sight = SightSense { distance: 20.0, lose_distance: 20.0, angle: 180.0, line_of_sight: false, needs_light: 0.0, ..Default::default() };
            object.perception = Perception { sight: Some(sight), ..object.perception.clone() };
        }
    }
    let mut app = app(&[]);
    app.init_asset::<bevy::gltf::Gltf>();
    app.init_resource::<nos_engine::bake::BakeCountdown>().init_resource::<CurrentLevel>();
    replace_level(app.world_mut(), &level);
    until_loaded(&mut app);
    let shut = position(&mut app, "Storage Door");
    let (mut opened, mut out, mut caught) = (false, false, false);
    for _ in 0..200 {
        run(&mut app, 0.1);
        opened |= position(&mut app, "Storage Door").distance(shut) > 0.3;
        out |= position(&mut app, "Stalker").x < 0.5;
        caught |= object_named_has(&mut app, "CaughtFade");
        if caught {
            break;
        }
    }
    assert!(opened && out && caught, "opened {opened}, came out {out}, caught {caught}: {}", position(&mut app, "Stalker"));
}

/// Caught: the player's view turned to it and held, the screen faded out, both put
/// back where they began, and the screen faded in.
#[test]
fn stalker_catching_holds_the_view_fades_out_and_puts_both_back() {
    let mut app = app(&[floor(), player(Vec3::ZERO), stalker_at(3.0, &[])]);
    let mut held = false;
    let mut faded = false;
    for _ in 0..40 {
        run(&mut app, 0.05);
        faded |= object_named_has(&mut app, "CaughtFade");
        if faded {
            break;
        }
    }
    assert!(faded, "caught from behind: the screen's cover");
    let start = Vec3::ZERO;
    for _ in 0..16 {
        run(&mut app, 0.05);
        let mut players = app.world_mut().query_filtered::<&Pawn, With<PlayerController>>();
        let yaw = players.single(app.world()).unwrap().yaw.rem_euclid(std::f32::consts::TAU);
        held |= (yaw - std::f32::consts::PI).abs() < 0.3;
    }
    assert!(held, "the player's view turned round to it");
    // Held: the controls do nothing.
    let before = position(&mut app, "Player");
    walk(&mut app, 0.3);
    assert!(position(&mut app, "Player").distance(before) < 0.05, "held still");
    run(&mut app, 1.0);
    assert!(position(&mut app, "Player").distance(start) < 0.2, "put back where they began");
    assert!((position(&mut app, "Stalker").z - 3.0).abs() < 0.1, "and it in its place");
    run(&mut app, 1.0);
    assert!(!object_named_has(&mut app, "CaughtFade"), "faded in again, the cover gone");
    walk(&mut app, 0.3);
    assert!(position(&mut app, "Player").distance(start) > 0.3, "the controls given back");
}

/// With no hold (`caught_hold` 0) a catch still fades out and puts the player back.
#[test]
fn stalker_catch_with_no_hold_still_fades_out_and_puts_the_player_back() {
    let mut app = app(&[floor(), player(Vec3::ZERO), stalker_at(3.0, &[("caught_hold", "0.0")])]);
    let mut caught = false;
    for _ in 0..40 {
        run(&mut app, 0.05);
        caught |= object_named_has(&mut app, "CaughtFade");
        if caught {
            break;
        }
    }
    assert!(caught, "never caught");
    let pawn = object_named(&mut app, "Player");
    nos_engine::teleport::teleport(app.world_mut(), pawn, Transform::from_xyz(0.0, 0.0, 2.2), false);
    run(&mut app, 0.9);
    assert!(position(&mut app, "Player").distance(Vec3::ZERO) < 0.2, "faded out and put back, though there was no hold");
    run(&mut app, 1.0);
    assert!(!object_named_has(&mut app, "CaughtFade"), "and faded in");
}

/// The editor's Start Here: the Stalker sends who it catches back to where this play
/// started, not to where the level has the player.
#[test]
fn stalker_sends_the_player_back_to_where_this_play_started() {
    use nos_engine::actor::start_play_at;
    let mut app = app(&[floor(), player(Vec3::ZERO), stalker_at(-3.0, &[])]);
    stop(&mut app);
    let put = |world: &mut World| {
        let player = world.query_filtered::<Entity, With<PlayerController>>().single(world).unwrap();
        assert!(start_play_at(world, player, Transform::from_xyz(6.0, 0.0, 6.0)));
    };
    app.add_systems(OnTransition { exited: EngineMode::Editing, entered: EngineMode::Playing }, put);
    app.world_mut().resource_mut::<NextState<EngineMode>>().set(EngineMode::Playing);
    run(&mut app, 0.3);
    assert!(position(&mut app, "Player").distance(Vec3::new(6.0, 0.0, 6.0)) < 0.05);

    // Right beside it.
    let beside = position(&mut app, "Stalker") + Vec3::X * 0.5;
    let player = app.world_mut().query_filtered::<Entity, With<PlayerController>>().single(app.world()).unwrap();
    nos_engine::teleport::teleport(app.world_mut(), player, Transform::from_translation(beside), false);
    // (Caught, the player is held a second and the screen fades out before they're put back.)
    run(&mut app, 2.0);
    let back = position(&mut app, "Player");
    assert!(back.distance(Vec3::new(6.0, 0.0, 6.0)) < 0.2, "{back}");
    stop(&mut app);
    assert_eq!(position(&mut app, "Player"), Vec3::ZERO);
}

/// The player's console command (PlayerCharacter.cpp's `console.add_command`):
/// `walk_speed` says how fast it walks, `walk_speed 6` sets it, as typed in the
/// editor's Console or the game's console; gone as play stops.
#[test]
fn the_players_walk_speed_command_sets_how_fast_it_walks() {
    use nos_engine::console::{ConsoleCommands, ConsoleInput};
    let mut app = app(&[floor(), player(Vec3::ZERO)]);
    let speed = |app: &mut App| {
        let mut query = app.world_mut().query_filtered::<&Character, With<PlayerController>>();
        query.single(app.world()).unwrap().walk_speed
    };
    assert_eq!(speed(&mut app), 4.0);
    let command = app.world().resource::<ConsoleCommands>().find("Walk_Speed").cloned().expect("the player's command");
    assert_eq!(command.owner(), Some(object_named(&mut app, "Player")));
    assert!(command.help.contains("walk_speed 6"), "{}", command.help);
    for typed in ["walk_speed 6", "walk_speed fast", "walk_speed -1", "walk_speed"] {
        app.world_mut().resource_mut::<ConsoleInput>().run(typed);
        app.update();
    }
    assert_eq!(speed(&mut app), 6.0, "not changed by what isn't a speed");
    walk(&mut app, 1.0);
    let z = position(&mut app, "Player").z;
    assert!(z < -4.6, "a second at 6 m/s, not 4: {z}");
    stop(&mut app);
    assert!(app.world().resource::<ConsoleCommands>().find("walk_speed").is_none());
}

/// Below the Apartment's kill height (Level Settings > World) the player is put
/// back where it began this play, by its PlayerCharacter, not removed.
#[test]
fn the_player_falling_out_of_the_apartment_is_put_back_where_it_began() {
    let level = Level::load(&level_path("Apartment")).unwrap();
    let kill_height = level.world.kill_height.expect("the Apartment has a kill height");
    assert!(kill_height < -1.0, "well under its floors: {kill_height}");

    let mut app = app(&[floor(), player(Vec3::new(1.0, 0.0, 2.0))]);
    app.insert_resource(level.world);
    let player = object_named(&mut app, "Player");
    for _ in 0..2 {
        let below = Transform::from_xyz(8.0, kill_height - 1.0, 8.0);
        nos_engine::teleport::teleport(app.world_mut(), player, below, false);
        run(&mut app, 0.2);
        let back = position(&mut app, "Player");
        assert!(back.distance(Vec3::new(1.0, 0.0, 2.0)) < 0.1, "{back}");
        assert!(app.world().get::<bevy::ecs::entity_disabling::Disabled>(player).is_none(), "not removed");
    }
}

extern "C" {
    /// The test-only C++ class in tests/cpp/Nesting.cpp.
    fn nesting_test_classes(count: *mut u32) -> *const *const nos_engine::actor::cpp::NosClass;
    /// And in tests/cpp/Mover.cpp.
    fn mover_test_classes(count: *mut u32) -> *const *const nos_engine::actor::cpp::NosClass;
    /// And in tests/cpp/NavProbe.cpp.
    fn nav_probe_test_classes(count: *mut u32) -> *const *const nos_engine::actor::cpp::NosClass;
    /// And in tests/cpp/Watcher.cpp.
    fn watcher_test_classes(count: *mut u32) -> *const *const nos_engine::actor::cpp::NosClass;
    /// And in tests/cpp/Timekeeper.cpp.
    fn timekeeper_test_classes(count: *mut u32) -> *const *const nos_engine::actor::cpp::NosClass;
    /// And in tests/cpp/SettingsProbe.cpp.
    fn settings_probe_test_classes(count: *mut u32) -> *const *const nos_engine::actor::cpp::NosClass;
    /// And in tests/cpp/Gatekeeper.cpp.
    fn gatekeeper_test_classes(count: *mut u32) -> *const *const nos_engine::actor::cpp::NosClass;
    /// And in tests/cpp/Hud.cpp.
    fn hud_test_classes(count: *mut u32) -> *const *const nos_engine::actor::cpp::NosClass;
    /// And in tests/cpp/PanelProbe.cpp.
    fn panel_probe_test_classes(count: *mut u32) -> *const *const nos_engine::actor::cpp::NosClass;
    /// And in tests/cpp/Controls.cpp.
    fn controls_test_classes(count: *mut u32) -> *const *const nos_engine::actor::cpp::NosClass;
    /// And in tests/cpp/InputProbe.cpp.
    fn input_probe_test_classes(count: *mut u32) -> *const *const nos_engine::actor::cpp::NosClass;
    /// And in tests/cpp/ActionProbe.cpp.
    fn action_probe_test_classes(count: *mut u32) -> *const *const nos_engine::actor::cpp::NosClass;
    /// And in tests/cpp/Jumper.cpp.
    fn jumper_test_classes(count: *mut u32) -> *const *const nos_engine::actor::cpp::NosClass;
    /// And in tests/cpp/LightProbe.cpp.
    fn light_probe_test_classes(count: *mut u32) -> *const *const nos_engine::actor::cpp::NosClass;
    /// And in tests/cpp/PerceptionProbe.cpp.
    fn perception_probe_test_classes(count: *mut u32) -> *const *const nos_engine::actor::cpp::NosClass;
    /// And in tests/cpp/EffectProbe.cpp.
    fn effect_probe_test_classes(count: *mut u32) -> *const *const nos_engine::actor::cpp::NosClass;
    /// And in tests/cpp/ArrayProbe.cpp.
    fn array_probe_test_classes(count: *mut u32) -> *const *const nos_engine::actor::cpp::NosClass;
    /// And in tests/cpp/ObjectProbe.cpp.
    fn object_probe_test_classes(count: *mut u32) -> *const *const nos_engine::actor::cpp::NosClass;
    /// And in tests/cpp/CurveProbe.cpp.
    fn curve_probe_test_classes(count: *mut u32) -> *const *const nos_engine::actor::cpp::NosClass;
    /// And in tests/cpp/DataProbe.cpp.
    fn data_probe_test_classes(count: *mut u32) -> *const *const nos_engine::actor::cpp::NosClass;
    /// `NosValue`'s and `NosClass`'s sizes and some members' places, as C++ has them.
    fn data_probe_layout(out: *mut u32) -> u32;
    /// And in tests/cpp/FieldInfoProbe.cpp.
    fn field_info_probe_test_classes(count: *mut u32) -> *const *const nos_engine::actor::cpp::NosClass;
    /// `NosField`'s size and where each member starts, as C++ lays it out.
    fn field_info_probe_layout(out: *mut u32) -> u32;
    /// And in tests/cpp/CommentProbe.cpp, its tooltips from its header's comments.
    fn comment_probe_test_classes(count: *mut u32) -> *const *const nos_engine::actor::cpp::NosClass;
    /// And in tests/cpp/SpawnProbe.cpp.
    fn spawn_probe_test_classes(count: *mut u32) -> *const *const nos_engine::actor::cpp::NosClass;
    /// And in tests/cpp/Stagehand.cpp.
    fn stagehand_test_classes(count: *mut u32) -> *const *const nos_engine::actor::cpp::NosClass;
    /// And in tests/cpp/Pusher.cpp.
    fn pusher_test_classes(count: *mut u32) -> *const *const nos_engine::actor::cpp::NosClass;
    /// And in tests/cpp/Carrier.cpp.
    fn carrier_test_classes(count: *mut u32) -> *const *const nos_engine::actor::cpp::NosClass;
    /// And in tests/cpp/AttachReader.cpp.
    fn attach_reader_test_classes(count: *mut u32) -> *const *const nos_engine::actor::cpp::NosClass;
    /// And in tests/cpp/HitProbe.cpp.
    fn hit_probe_test_classes(count: *mut u32) -> *const *const nos_engine::actor::cpp::NosClass;
    /// And in tests/cpp/FloorProbe.cpp.
    fn floor_probe_test_classes(count: *mut u32) -> *const *const nos_engine::actor::cpp::NosClass;
    /// And in tests/cpp/SurfaceProbe.cpp.
    fn surface_probe_test_classes(count: *mut u32) -> *const *const nos_engine::actor::cpp::NosClass;
    /// And in tests/cpp/ModelProbe.cpp.
    fn model_probe_test_classes(count: *mut u32) -> *const *const nos_engine::actor::cpp::NosClass;
    /// And in tests/cpp/PauseProbe.cpp.
    fn pause_probe_test_classes(count: *mut u32) -> *const *const nos_engine::actor::cpp::NosClass;
    /// And in tests/cpp/WorldProbe.cpp.
    fn world_probe_test_classes(count: *mut u32) -> *const *const nos_engine::actor::cpp::NosClass;
    /// Built from `cpp/ClassReader.cpp`.
    fn class_reader_test_classes(count: *mut u32) -> *const *const nos_engine::actor::cpp::NosClass;
    /// And in tests/cpp/CollisionProbe.cpp.
    fn collision_probe_test_classes(count: *mut u32) -> *const *const nos_engine::actor::cpp::NosClass;
    /// And in tests/cpp/ComponentProbe.cpp.
    fn component_probe_test_classes(count: *mut u32) -> *const *const nos_engine::actor::cpp::NosClass;
    /// And in tests/cpp/EventSender.cpp.
    fn event_sender_test_classes(count: *mut u32) -> *const *const nos_engine::actor::cpp::NosClass;
    /// And in tests/cpp/SoundProbe.cpp.
    fn sound_probe_test_classes(count: *mut u32) -> *const *const nos_engine::actor::cpp::NosClass;
    /// And in tests/cpp/ParticleProbe.cpp.
    fn particle_probe_test_classes(count: *mut u32) -> *const *const nos_engine::actor::cpp::NosClass;
}

/// A C++ `nos::Character` that walks to a place and back, with what it tagged
/// itself (how each move ended).
fn mover_moves(extra: &[LevelObjectData]) -> (Vec<String>, Vec3, f32) {
    let mut app = test_app_with(60.0, GamePlugin);
    app.add_cpp_game(mover_test_classes);
    app.world_mut().spawn(player_camera());
    // A player without the Apartment's class, which sets its own speed.
    let player = LevelObjectData::new("Player", Transform::from_xyz(5.0, 0.0, 5.0), ObjectKind::Player);
    for object in [floor(), player].iter().chain(extra) {
        spawn_object(app.world_mut(), object);
    }
    let fields = [("z", "-3.0"), ("other", "\"Player\"")];
    let mover = LevelObjectData::new("Mover", Transform::IDENTITY, ObjectKind::Mannequin).with_actor(actor("Mover", &fields));
    let mover = spawn_object(app.world_mut(), &mover);
    run(&mut app, 12.0);
    let tags = app.world().get::<nos_engine::level::Tags>(mover).map(|t| t.0.clone()).unwrap_or_default();
    let player_speed = {
        let mut query = app.world_mut().query_filtered::<&Character, With<PlayerController>>();
        query.single(app.world()).unwrap().walk_speed
    };
    (tags, position(&mut app, "Mover"), player_speed)
}

#[test]
fn cpp_characters_hear_how_their_moves_ended() {
    let (tags, at, player_speed) = mover_moves(&[]);
    assert_eq!(tags, ["Speed", "OtherSpeed", "Going", "Move1.Arrived", "Move2.Arrived"]);
    assert!(at.xz().length() < 0.25, "back where it started: {at}");
    assert_eq!(player_speed, 1.5, "movement.set_max_walk_speed_of from C++");

    // A wall across the way: the first move ends Blocked, and it can still go back.
    let wall = solid(Shape::Cuboid { size: [4.0, 2.0, 0.2] }, Transform::from_xyz(0.0, 1.0, -1.5));
    let (tags, at, _) = mover_moves(&[wall.clone()]);
    assert_eq!(tags, ["Speed", "OtherSpeed", "Going", "Move1.Blocked", "Move2.Arrived"]);
    assert!(at.xz().length() < 0.25, "{at}");

    // In Navigation Bounds: round the wall there and back.
    let (tags, at, _) = mover_moves(&[wall, navigation_bounds()]);
    assert_eq!(tags, ["Speed", "OtherSpeed", "Going", "Move1.Arrived", "Move2.Arrived"]);
    assert!(at.xz().length() < 0.25, "{at}");
}

/// Navigation Bounds 20 m across round the middle, from the floor up.
fn navigation_bounds() -> LevelObjectData {
    let bounds = nos_engine::nav::NavigationBounds { size: [20.0, 4.0, 20.0] };
    LevelObjectData::new("Navigation Bounds", Transform::from_xyz(0.0, 2.0, 0.0), ObjectKind::NavigationBounds(bounds))
}

#[test]
fn cpp_classes_ask_the_navigation_mesh() {
    let mut app = test_app_with(60.0, GamePlugin);
    app.add_cpp_game(nav_probe_test_classes);
    // A wall from x -4 to 2 between the probe and z -4.
    let wall = solid(Shape::Cuboid { size: [6.0, 2.0, 0.2] }, Transform::from_xyz(-1.0, 1.0, -1.5));
    for object in [floor(), wall, navigation_bounds()] {
        spawn_object(app.world_mut(), &object);
    }
    let fields = [("to_x", "0.0"), ("to_z", "-4.0")];
    let probe = LevelObjectData::new("Probe", Transform::IDENTITY, ObjectKind::Empty).with_actor(actor("NavProbe", &fields));
    let probe = spawn_object(app.world_mut(), &probe);
    run(&mut app, 3.0);
    let tags = app.world().get::<nos_engine::level::Tags>(probe).map(|t| t.0.clone()).unwrap_or_default();
    assert_eq!(tags, ["Building", "Path", "Round", "Projected", "OffMesh", "Random"]);
}

#[test]
fn cpp_senses_say_what_is_drawn_and_in_sight() {
    let mut app = test_app_with(60.0, GamePlugin);
    app.add_cpp_game(watcher_test_classes);
    // No player: the camera stays here, looking down -Z.
    let view = app.world_mut().spawn(player_camera()).insert(Transform::from_xyz(0.0, 1.5, 0.0)).id();
    spawn_object(app.world_mut(), &floor());
    let other = LevelObjectData { name: "Box".into(), ..solid(Shape::Cuboid { size: [1.0; 3] }, Transform::from_xyz(0.0, 1.5, -10.0)) };
    spawn_object(app.world_mut(), &other);
    let watcher = LevelObjectData::new("Watcher", Transform::from_xyz(0.0, 0.0, -4.0), ObjectKind::Mannequin)
        .with_actor(actor("Watcher", &[("other", "\"Box\"")]));
    let watcher = spawn_object(app.world_mut(), &watcher);
    let tags = |app: &mut App| {
        let mut tags = app.world().get::<nos_engine::level::Tags>(watcher).map(|t| t.0.clone()).unwrap_or_default();
        tags.sort();
        tags
    };
    run(&mut app, 0.5);
    assert_eq!(tags(&mut app), ["Drawn", "OtherDrawn", "SeesFromAbove", "SeesOther"]);

    // A wall between them: no line, but over it; the box is still drawn (in the
    // view is enough, it's behind a wall).
    let wall = solid(Shape::Cuboid { size: [3.0, 3.0, 0.2] }, Transform::from_xyz(0.0, 1.5, -7.0));
    spawn_object(app.world_mut(), &wall);
    run(&mut app, 0.5);
    assert_eq!(tags(&mut app), ["Drawn", "OtherDrawn", "SeesFromAbove"]);

    // The camera turned away: nothing drawn once 0.2 s have gone by.
    app.world_mut().entity_mut(view).insert(Transform::from_xyz(0.0, 1.5, 0.0).looking_to(Vec3::Z, Vec3::Y));
    run(&mut app, 0.5);
    assert_eq!(tags(&mut app), ["SeesFromAbove"]);
}

/// Collision filters from C++: what Bars (Sight ignored, as the Apartment's
/// window bar) and a Wall behind them collide as, rays of each kind and what they
/// say the two are made of (the Wall a physics material, Bars none), a response,
/// a filter and the events set from code; all as before after Stop.
#[test]
fn cpp_collision_filters_and_rays_of_a_kind() {
    use nos_engine::collision::{CollisionFilter, CollisionResponse, ObjectCollision, STATIC};
    let mut app = test_app_with(60.0, GamePlugin);
    app.add_cpp_game(collision_probe_test_classes);
    let block = |name: &str, z: f32| LevelObjectData {
        name: name.into(),
        ..solid(Shape::Cuboid { size: [1.0; 3] }, Transform::from_xyz(0.0, 1.0, z)).with_static()
    };
    let probe = spawn_object(app.world_mut(), &block("Probe", 0.0).with_actor(actor("CollisionProbe", &[])));
    let see_through = ObjectCollision {
        filter: CollisionFilter::CUSTOM.into(),
        custom: Some(CollisionFilter::new("", STATIC).with("Sight", CollisionResponse::Ignore)),
        ..Default::default()
    };
    spawn_object(app.world_mut(), &LevelObjectData { collision: see_through, ..block("Bars", -3.0) });
    let mut brick_wall = block("Wall", -6.0);
    brick_wall.collision.physics_material = "Physics/Brick.physmat.ron".into();
    let wall = spawn_object(app.world_mut(), &brick_wall);
    let brick = [("Physics/Brick.physmat.ron".to_owned(), "(friction: 0.8, surface: \"Brick\")".to_owned())];
    app.world_mut().resource_mut::<nos_engine::actor::DataAssets>().read_instead(brick.into_iter().collect());
    run(&mut app, 0.7);
    let mut tags = app.world().get::<nos_engine::level::Tags>(probe).map(|t| t.0.clone()).unwrap_or_default();
    tags.sort();
    let expected = [
        "BarsCustom", "BarsDefault", "CameraStopped", "KeptOnUnknown", "Overlaps", "Quiet", "SawBrick", "SawWall", "SelfCustom",
        "SightIgnored", "SolidWall", "WallGone", "WallNoCollision",
    ];
    assert_eq!(tags, expected);
    stop(&mut app);
    assert_eq!(app.world().get::<ObjectCollision>(wall), Some(&brick_wall.collision), "the Wall is Default again after Stop, of its brick");
    assert!(app.world().get::<ObjectCollision>(probe).is_none(), "and the probe");
}

#[test]
fn cpp_finds_an_objects_components_and_hears_their_volumes() {
    use nos_engine::level::ObjectComponentData;
    let mut app = test_app_with(60.0, GamePlugin);
    app.add_cpp_game(component_probe_test_classes);
    spawn_object(app.world_mut(), &floor().with_static());
    let mut probe = LevelObjectData::new("Probe", Transform::from_xyz(0.0, 1.0, 0.0), ObjectKind::Empty).with_actor(actor("ComponentProbe", &[]));
    let mut doorway = ObjectComponentData::new("Collision Volume", "Doorway").unwrap();
    doorway.transform = (&Transform::from_xyz(2.0, 0.0, 0.0)).into();
    probe.components = vec![ObjectComponentData::new("Point Light", "Bulb").unwrap(), doorway];
    let probe = spawn_object(app.world_mut(), &probe);
    let mut falling = solid(Shape::Cuboid { size: [0.4; 3] }, Transform::from_xyz(2.0, 4.0, 0.0)).with_physics(2.0);
    falling.name = "Crate".into();
    spawn_object(app.world_mut(), &falling);
    run(&mut app, 2.0);
    let mut tags = app.world().get::<nos_engine::level::Tags>(probe).map(|t| t.0.clone()).unwrap_or_default();
    tags.sort();
    assert_eq!(tags, ["Brighter", "FoundBulb", "InCrate", "Named", "NoShade", "Overlapping", "Owner", "Two"]);
    stop(&mut app);
    let bulb = nos_engine::level::components::component_entities(app.world(), probe)[0];
    let intensity = app.world().get::<nos_engine::render::NosPointLight>(bulb).unwrap().intensity;
    assert_eq!(intensity, nos_engine::render::NosPointLight::default().intensity, "as it was again after Stop");
}

/// C++ component classes on an object beside its own class: one from the level with
/// its settings, one added from code; which volume the crate came into, and Gate
/// removed from code telling what was in it. Stop puts back the level's.
#[test]
fn cpp_component_classes_are_added_and_removed_and_tell_which_volume() {
    use nos_engine::level::{components::component_entities, ObjectComponentData};
    let mut app = test_app_with(60.0, GamePlugin);
    app.add_cpp_game(component_probe_test_classes);
    spawn_object(app.world_mut(), &floor().with_static());
    let mut adder = LevelObjectData::new("Adder", Transform::from_xyz(0.0, 1.0, 0.0), ObjectKind::Empty).with_actor(actor("ComponentAdder", &[]));
    let mut gate = ObjectComponentData::new("Collision Volume", "Gate").unwrap();
    gate.transform = (&Transform::from_xyz(2.0, 0.0, 0.0)).into();
    gate.actor = Some(actor("Beacon", &[("glow", "2.0")]));
    adder.components = vec![gate];
    let placed = adder.clone();
    let adder = spawn_object(app.world_mut(), &adder);
    let mut falling = solid(Shape::Cuboid { size: [0.4; 3] }, Transform::from_xyz(2.0, 4.0, 0.0)).with_physics(2.0);
    falling.name = "Crate".into();
    spawn_object(app.world_mut(), &falling);
    run(&mut app, 2.0);
    let mut tags = app.world().get::<nos_engine::level::Tags>(adder).map(|t| t.0.clone()).unwrap_or_default();
    tags.sort();
    let expected = [
        "AddedBeacon", "AddedLamp", "BeaconBegan", "BeaconEnded", "BeaconGlow2", "BeaconSaw", "InGate", "InObject", "NotAnObjectClass",
        "OutGate", "OutObject", "Removed", "Three",
    ];
    assert_eq!(tags, expected);
    stop(&mut app);
    assert_eq!(component_entities(app.world(), adder).len(), 1, "the level's Gate back, the added ones gone");
    assert_eq!(nos_engine::level::object_data(app.world().entity(adder)).unwrap(), placed);
}

/// C++ putting an object's components on one another (one on another in the level too),
/// refused in a loop, onto another object and at a point that isn't there; one removed,
/// what was on it goes on what it was on, where it is, its class going on; Stop puts
/// them back as the level has them.
#[test]
fn cpp_puts_components_on_components() {
    use nos_engine::level::{components::component_entities, LevelAttach, ObjectComponentData};
    let mut app = test_app_with(60.0, GamePlugin);
    app.add_cpp_game(component_probe_test_classes);
    let mut mover = LevelObjectData::new("Mover", Transform::from_xyz(0.0, 1.0, 0.0), ObjectKind::Empty).with_actor(actor("ComponentMover", &[]));
    let mut arm = ObjectComponentData::new("Point Light", "Arm").unwrap();
    arm.transform = (&Transform::from_xyz(0.0, 2.0, 0.0)).into();
    let mut clapper = ObjectComponentData::new("Sound", "Clapper").unwrap();
    clapper.attach = Some(LevelAttach::to("Arm"));
    clapper.actor = Some(actor("Beacon", &[]));
    mover.components = vec![arm, ObjectComponentData::new("Sound", "Bell").unwrap(), clapper];
    let placed = mover.clone();
    let mover = spawn_object(app.world_mut(), &mover);
    spawn_object(app.world_mut(), &LevelObjectData::new("Other", Transform::IDENTITY, ObjectKind::Empty));
    run(&mut app, 0.3);
    let mut tags = app.world().get::<nos_engine::level::Tags>(mover).map(|t| t.0.clone()).unwrap_or_default();
    tags.sort();
    assert_eq!(tags, ["Back", "BeaconBegan", "BellOnObject", "ClapperOnArm", "ClapperOnObject", "ClapperStays", "NoLoop", "NoPoint", "NotOther", "OnArm"]);
    let [_, bell, clapper] = component_entities(app.world(), mover)[..] else { panic!("three") };
    let at = app.world().get::<GlobalTransform>(bell).unwrap().translation();
    assert!(at.abs_diff_eq(Vec3::new(0.0, 3.5, 0.0), 1e-4), "let go of where it was on the arm: {at}");
    let at = app.world().get::<GlobalTransform>(clapper).unwrap().translation();
    assert!(at.abs_diff_eq(Vec3::new(0.0, 3.0, 0.0), 1e-4), "on the object where it was on the arm: {at}");
    assert_eq!(app.world().get::<ChildOf>(clapper).map(ChildOf::parent), Some(mover));
    stop(&mut app);
    app.update();
    let at = app.world().get::<GlobalTransform>(bell).unwrap().translation();
    assert!(at.abs_diff_eq(Vec3::new(0.0, 1.0, 0.0), 1e-4), "on its object as the level has it: {at}");
    assert_eq!(nos_engine::level::object_data(app.world().entity(mover)).unwrap(), placed);
}

/// The Apartment's Spin, a component's class: its component turns round its own up,
/// its object stays.
#[test]
fn spin_turns_its_component_and_not_its_object() {
    use nos_engine::level::{components::component_entities, ObjectComponentData};
    let mut app = game_app(GamePlugin);
    let mut fan = LevelObjectData::new("Fan", Transform::from_xyz(0.0, 2.0, 0.0), ObjectKind::Empty);
    let mut blades = ObjectComponentData::of_class("Spin", "Blades");
    blades.actor = Some(actor("Spin", &[("speed", "180.0")]));
    fan.components = vec![blades];
    let fan = spawn_object(app.world_mut(), &fan);
    let blades = component_entities(app.world(), fan)[0];
    assert!(app.world().resource::<nos_engine::actor::ActorRegistry>().0["Spin"].component, "a component's class");
    run(&mut app, 0.5);
    let (turned, _) = app.world().get::<Transform>(blades).unwrap().rotation.to_axis_angle();
    let angle = app.world().get::<Transform>(blades).unwrap().rotation.angle_between(Quat::IDENTITY).to_degrees();
    assert!((60.0..100.0).contains(&angle), "about 90 degrees in half a second: {angle}");
    assert!(turned.y.abs() > 0.99, "round its up: {turned}");
    assert_eq!(app.world().get::<Transform>(fan).unwrap().rotation, Quat::IDENTITY, "its object stays");
    stop(&mut app);
    assert_eq!(app.world().get::<Transform>(blades).unwrap().rotation, Quat::IDENTITY, "as placed after Stop");
}

/// An object with one of the Apartment's moving component classes on a component of its
/// own called `name`, at `at`, and the component's entity.
fn with_mover(app: &mut App, object: &str, at: Vec3, name: &str, class: &str, fields: &[(&str, &str)]) -> (Entity, Entity) {
    use nos_engine::level::{components::component_entities, ObjectComponentData};
    let mut data = LevelObjectData::new(object, Transform::from_translation(at), ObjectKind::Empty);
    let mut component = ObjectComponentData::of_class(class, name);
    component.actor = Some(actor(class, fields));
    data.components = vec![component];
    let object = spawn_object(app.world_mut(), &data);
    (object, component_entities(app.world(), object)[0])
}

/// Spin with Moves Object turns its whole object, round the object's own up.
#[test]
fn spin_can_turn_its_whole_object() {
    let mut app = game_app(GamePlugin);
    let (wheel, spoke) = with_mover(&mut app, "Wheel", Vec3::new(1.0, 2.0, 0.0), "Spoke", "Spin", &[("speed", "180.0"), ("moves_object", "true")]);
    run(&mut app, 0.5);
    let turned = app.world().get::<Transform>(wheel).unwrap();
    let angle = turned.rotation.angle_between(Quat::IDENTITY).to_degrees();
    assert!((60.0..100.0).contains(&angle), "about 90 degrees in half a second: {angle}");
    assert_eq!(turned.translation, Vec3::new(1.0, 2.0, 0.0), "where it was");
    assert_eq!(app.world().get::<Transform>(spoke).unwrap().rotation, Quat::IDENTITY, "the component as on its object");
    stop(&mut app);
    assert_eq!(app.world().get::<Transform>(wheel).unwrap().rotation, Quat::IDENTITY, "as placed after Stop");
}

/// The Apartment's FloatUpDown bobs its component up and down by its height, starting where
/// it's placed; with Moves Object, its object; beside a Spin on the same object, both
/// move it (it turns as it bobs).
#[test]
fn float_up_down_bobs_up_and_down() {
    use nos_engine::level::{components::component_entities, ObjectComponentData};
    let mut app = game_app(GamePlugin);
    let (buoy, bob) = with_mover(&mut app, "Buoy", Vec3::new(0.0, 1.0, 0.0), "Bob", "FloatUpDown", &[("height", "0.5"), ("seconds", "2.0")]);
    let mut ghost = LevelObjectData::new("Ghost", Transform::from_xyz(3.0, 1.0, 0.0), ObjectKind::Empty);
    let mut hover = ObjectComponentData::of_class("FloatUpDown", "Hover");
    hover.actor = Some(actor("FloatUpDown", &[("height", "0.5"), ("seconds", "2.0"), ("moves_object", "true")]));
    let mut turn = ObjectComponentData::of_class("Spin", "Turn");
    turn.actor = Some(actor("Spin", &[("speed", "90.0"), ("moves_object", "true")]));
    ghost.components = vec![hover, turn];
    let ghost = spawn_object(app.world_mut(), &ghost);
    let hover = component_entities(app.world(), ghost)[0];
    app.update();
    let (mut highest, mut lowest) = (f32::MIN, f32::MAX);
    for _ in 0..150 {
        app.update();
        let y = app.world().get::<Transform>(bob).unwrap().translation.y;
        (highest, lowest) = (highest.max(y), lowest.min(y));
        let ghost_at = app.world().get::<Transform>(ghost).unwrap().translation;
        assert!((ghost_at.y - 1.0 - y).abs() < 1e-4, "the ghost bobs as the bob does, from 1 m up: {ghost_at}, {y}");
    }
    assert!((highest - 0.5).abs() < 0.01 && (lowest + 0.5).abs() < 0.01, "0.5 m above and below: {highest}, {lowest}");
    assert_eq!(app.world().get::<Transform>(buoy).unwrap().translation, Vec3::new(0.0, 1.0, 0.0), "its object stays");
    let ghost_at = app.world().get::<Transform>(ghost).unwrap();
    assert!(ghost_at.rotation.angle_between(Quat::IDENTITY) > 1.0, "and the Spin turns it too: {ghost_at:?}");
    assert_eq!(ghost_at.translation.xz(), Vec2::new(3.0, 0.0), "up and down only");
    assert_eq!(app.world().get::<Transform>(hover).unwrap().translation, Vec3::ZERO);
    stop(&mut app);
    assert_eq!(app.world().get::<Transform>(bob).unwrap().translation, Vec3::ZERO, "as placed after Stop");
    assert_eq!(*app.world().get::<Transform>(ghost).unwrap(), Transform::from_xyz(3.0, 1.0, 0.0));
}

/// Two Empties for MoveBetweenPoints to go to: "A" at (2, 1, 0) and "B" at (2, 1, 2).
fn points() -> [LevelObjectData; 2] {
    [
        LevelObjectData::new("A", Transform::from_xyz(2.0, 1.0, 0.0), ObjectKind::Empty),
        LevelObjectData::new("B", Transform::from_xyz(2.0, 1.0, 2.0), ObjectKind::Empty),
    ]
}

/// The Apartment's MoveBetweenPoints takes its object from where it was through its
/// points at its speed, waits at each, and from the last straight back to the start
/// and round again; Stop puts it back.
#[test]
fn move_between_points_goes_round_its_points() {
    let mut app = game_app(GamePlugin);
    for point in points() {
        spawn_object(app.world_mut(), &point);
    }
    let fields = [("points", r#"["A", "B"]"#), ("speed", "2.0"), ("wait", "0.5"), ("moves_object", "true")];
    let (lift, _) = with_mover(&mut app, "Lift", Vec3::new(0.0, 1.0, 0.0), "Mover", "MoveBetweenPoints", &fields);
    let at = |app: &mut App| app.world().get::<Transform>(lift).unwrap().translation;
    run(&mut app, 0.5);
    assert!(at(&mut app).abs_diff_eq(Vec3::new(1.0, 1.0, 0.0), 0.1), "halfway to A: {}", at(&mut app));
    run(&mut app, 0.9);
    assert!(at(&mut app).abs_diff_eq(Vec3::new(2.0, 1.0, 0.0), 1e-4), "waiting at A: {}", at(&mut app));
    // Waits until 1.5 s, then on to B.
    run(&mut app, 0.6);
    assert!(at(&mut app).abs_diff_eq(Vec3::new(2.0, 1.0, 1.0), 0.1), "halfway to B, after waiting: {}", at(&mut app));
    // From B (at 2.5 s, waits until 3 s) straight back to the start, 2.83 m: there at 4.4 s.
    run(&mut app, 2.6);
    assert!(at(&mut app).abs_diff_eq(Vec3::new(0.0, 1.0, 0.0), 1e-4), "back where it started: {}", at(&mut app));
    run(&mut app, 0.8);
    assert!(at(&mut app).x > 0.5 && at(&mut app).z.abs() < 1e-4, "round again, to A: {}", at(&mut app));
    stop(&mut app);
    assert_eq!(at(&mut app), Vec3::new(0.0, 1.0, 0.0), "as placed after Stop");
}

/// MoveBetweenPoints with Ping Pong comes back the way it came, and with Loop off stops
/// where it started; a component of an object turned and moved goes to the points'
/// places in the world, its object staying; with Start Moving off it waits for "start",
/// and "stop" stops it where it is (told by a C++ class, as a game would).
#[test]
fn move_between_points_ping_pongs_and_waits_for_start() {
    use nos_engine::level::{components::component_entities, ObjectComponentData};
    let mut app = test_app_with(60.0, GamePlugin);
    app.add_cpp_game(event_sender_test_classes);
    for point in points() {
        spawn_object(app.world_mut(), &point);
    }
    let fields = [("points", r#"["A", "B"]"#), ("speed", "2.0"), ("ping_pong", "true"), ("loop", "false"), ("moves_object", "true")];
    let (shuttle, _) = with_mover(&mut app, "Shuttle", Vec3::new(0.0, 1.0, 0.0), "Mover", "MoveBetweenPoints", &fields);
    // Turned and 2 m up; its Car 1 m below it, in the world where the shuttle starts.
    let place = Transform::from_xyz(0.0, 2.0, 0.0).with_rotation(Quat::from_rotation_y(1.0));
    let sender = [("component", r#""Car""#), ("names", r#"["start", "stop", "start"]"#), ("every", "0.5")];
    let mut turned = LevelObjectData::new("Turned", place, ObjectKind::Empty).with_actor(actor("EventSender", &sender));
    let mut car = ObjectComponentData::of_class("MoveBetweenPoints", "Car");
    car.transform = (&Transform::from_xyz(0.0, -1.0, 0.0)).into();
    car.actor = Some(actor("MoveBetweenPoints", &[("points", r#"["A"]"#), ("speed", "1.0"), ("start_moving", "false"), ("loop", "false")]));
    turned.components = vec![car];
    let turned = spawn_object(app.world_mut(), &turned);
    let car = component_entities(app.world(), turned)[0];
    let world_at = |app: &mut App, e: Entity| app.world().get::<GlobalTransform>(e).unwrap().translation();
    let gone = |app: &mut App| world_at(app, car).distance(Vec3::new(0.0, 1.0, 0.0));
    run(&mut app, 0.75);
    let stopped = gone(&mut app);
    assert!((0.4..0.6).contains(&stopped), "half a second's way, then stopped: {stopped}");
    run(&mut app, 0.2);
    assert!((gone(&mut app) - stopped).abs() < 1e-4, "still stopped: {}", gone(&mut app));
    run(&mut app, 0.45);
    assert!(world_at(&mut app, shuttle).abs_diff_eq(Vec3::new(2.0, 1.0, 0.8), 0.1), "on to B: {}", world_at(&mut app, shuttle));
    assert!(gone(&mut app) > stopped + 0.2, "started again");
    run(&mut app, 2.0);
    assert!(world_at(&mut app, shuttle).abs_diff_eq(Vec3::new(1.2, 1.0, 0.0), 0.1), "back past A: {}", world_at(&mut app, shuttle));
    run(&mut app, 1.0);
    assert!(world_at(&mut app, shuttle).abs_diff_eq(Vec3::new(0.0, 1.0, 0.0), 1e-4), "stopped where it started: {}", world_at(&mut app, shuttle));
    assert!(world_at(&mut app, car).abs_diff_eq(Vec3::new(2.0, 1.0, 0.0), 1e-3), "at A in the world: {}", world_at(&mut app, car));
    assert_eq!(*app.world().get::<Transform>(turned).unwrap(), place, "its object stays");
    let tags = app.world().get::<nos_engine::level::Tags>(turned).map(|t| t.0.clone()).unwrap_or_default();
    assert_eq!(tags, ["Sent"]);
}

/// The Apartment's OpenClose turns (and slides) its component open over its time and
/// back on the events "open", "toggle" and "close" (told by a C++ class, as a game would),
/// eased; one set to start open is open as play starts; Stop puts them back.
#[test]
fn open_close_opens_and_shuts_on_its_events() {
    use nos_engine::level::{components::component_entities, ObjectComponentData};
    let mut app = test_app_with(60.0, GamePlugin);
    app.add_cpp_game(event_sender_test_classes);
    let sender = [("component", r#""Door""#), ("names", r#"["open", "toggle", "close", "open"]"#), ("every", "1.0")];
    let mut cupboard = LevelObjectData::new("Cupboard", Transform::from_xyz(0.0, 1.0, 0.0), ObjectKind::Empty).with_actor(actor("EventSender", &sender));
    let mut door = ObjectComponentData::of_class("OpenClose", "Door");
    door.transform = (&Transform::from_xyz(0.5, 0.0, 0.0)).into();
    door.actor = Some(actor("OpenClose", &[("angle", "90.0"), ("slide_y", "0.2"), ("seconds", "0.5")]));
    let mut drawer = ObjectComponentData::of_class("OpenClose", "Drawer");
    drawer.actor = Some(actor("OpenClose", &[("angle", "0.0"), ("slide_z", "0.4"), ("start_open", "true")]));
    cupboard.components = vec![door, drawer];
    let cupboard = spawn_object(app.world_mut(), &cupboard);
    let [door, drawer] = component_entities(app.world(), cupboard)[..] else { panic!("two") };
    let door_at = |app: &mut App| *app.world().get::<Transform>(door).unwrap();
    let open_by = |app: &mut App| door_at(app).rotation.angle_between(Quat::IDENTITY).to_degrees();
    run(&mut app, 0.1);
    assert_eq!(app.world().get::<Transform>(drawer).unwrap().translation, Vec3::new(0.0, 0.0, 0.4), "open as play starts");
    run(&mut app, 0.6);
    assert!((open_by(&mut app) - 90.0).abs() < 0.01, "open: {}", open_by(&mut app));
    assert!(door_at(&mut app).translation.abs_diff_eq(Vec3::new(0.5, 0.2, 0.0), 1e-4), "slid up as it turned: {:?}", door_at(&mut app));
    let (axis, _) = door_at(&mut app).rotation.to_axis_angle();
    assert!(axis.y > 0.99, "round its up: {axis}");
    run(&mut app, 1.0);
    assert!(open_by(&mut app) < 0.01, "toggled shut: {}", open_by(&mut app));
    run(&mut app, 1.0);
    assert!(open_by(&mut app) < 0.01, "close leaves it shut");
    run(&mut app, 0.55);
    let halfway = open_by(&mut app);
    // Told at 3 s (each of its sender's timers a frame or so late), half a second to open.
    assert!((10.0..80.0).contains(&halfway), "opening again: {halfway}");
    stop(&mut app);
    assert_eq!(door_at(&mut app), Transform::from_xyz(0.5, 0.0, 0.0), "as placed after Stop");
    assert_eq!(app.world().get::<Transform>(drawer).unwrap().translation, Vec3::ZERO);
}

#[test]
fn cpp_timers_call_back_and_rays_hit() {
    let mut app = test_app_with(60.0, GamePlugin);
    app.add_cpp_game(timekeeper_test_classes);
    let block = |name: &str, z: f32| LevelObjectData {
        name: name.into(),
        ..solid(Shape::Cuboid { size: [1.0; 3] }, Transform::from_xyz(0.0, 1.0, z))
    };
    let keeper = spawn_object(app.world_mut(), &block("Timekeeper", 0.0).with_actor(actor("Timekeeper", &[])));
    let near = spawn_object(app.world_mut(), &block("Near", -3.0));
    let far = spawn_object(app.world_mut(), &block("Far", -6.0));
    let tags = |app: &mut App, e: Entity| {
        let mut tags = app.world().get::<nos_engine::level::Tags>(e).map(|t| t.0.clone()).unwrap_or_default();
        tags.sort();
        tags
    };
    run(&mut app, 0.1);
    assert_eq!(tags(&mut app, keeper), ["CancelledAtOnce", "EveryZeroRefused", "Waiting"]);
    assert!(tags(&mut app, near).is_empty());

    // The one-off timer after 0.2 s, and its rays: not itself, then past Near.
    run(&mut app, 0.25);
    assert_eq!(tags(&mut app, keeper), ["After", "CancelledAtOnce", "EveryZeroRefused", "Waiting"]);
    assert_eq!(tags(&mut app, near), ["Traced"]);
    assert_eq!(tags(&mut app, far), ["TracedPast"]);

    // The repeating one cancelled itself at its third call; the cancelled one never came.
    run(&mut app, 1.5);
    assert_eq!(tags(&mut app, keeper), ["After", "Beat3", "CancelledAtOnce", "EveryZeroRefused", "Waiting"]);

}

#[test]
fn cpp_routines_call_wait_and_go_on_in_order() {
    let mut app = test_app_with(60.0, GamePlugin);
    app.add_cpp_game(stagehand_test_classes);
    let hand = LevelObjectData::new("Stagehand", Transform::IDENTITY, ObjectKind::Empty).with_actor(actor("Stagehand", &[]));
    let hand = spawn_object(app.world_mut(), &hand);
    let tags = |app: &mut App| {
        let mut tags = app.world().get::<nos_engine::level::Tags>(hand).map(|t| t.0.clone()).unwrap_or_default();
        tags.sort();
        tags
    };
    let tag = |app: &mut App, tag: &str| app.world_mut().get_mut::<nos_engine::level::Tags>(hand).unwrap().0.push(tag.into());
    let without = |tags: Vec<String>| tags.into_iter().filter(|t| t != "ZeroNextFrame").collect::<Vec<_>>();
    run(&mut app, 0.1);
    assert_eq!(tags(&mut app), ["CancelledAtOnce", "Dark", "EmptyRefused", "ZeroNextFrame"]);

    // After the wait; then it waits until it's tagged "Open", asking each frame.
    run(&mut app, 0.3);
    assert_eq!(without(tags(&mut app)), ["CancelledAtOnce", "Dark", "EmptyRefused", "Scream"]);
    // "go" arriving now, before it waits for "go", doesn't count.
    tag(&mut app, "Go");
    run(&mut app, 0.5);
    assert_eq!(without(tags(&mut app)), ["CancelledAtOnce", "Dark", "EmptyRefused", "Scream"]);
    tag(&mut app, "Open");
    run(&mut app, 0.1);
    assert_eq!(without(tags(&mut app)), ["CancelledAtOnce", "Dark", "EmptyRefused", "Open", "Opened", "Scream"]);

    // Then the event "go", which it sends itself when tagged "Go"; the step
    // that threw ended its routine.
    run(&mut app, 0.5);
    assert!(!tags(&mut app).contains(&"Bow".to_owned()), "waits for the event; the early go didn't count");
    tag(&mut app, "Go");
    run(&mut app, 0.1);
    let done = ["Bow", "CancelledAtOnce", "Dark", "EmptyRefused", "Open", "Opened", "Scream", "ThrowEnded", "ZeroNextFrame"];
    assert_eq!(tags(&mut app), done);

    // A routine started from on_event("again") doesn't hear that "again", only the next.
    tag(&mut app, "Again");
    run(&mut app, 0.2);
    assert!(!tags(&mut app).contains(&"Encore".to_owned()));
    tag(&mut app, "Again");
    run(&mut app, 0.1);
    let mut done = done.to_vec();
    done.push("Encore");
    done.sort();
    assert_eq!(tags(&mut app), done);

    // cancel_all stops the one still waiting 5 s.
    tag(&mut app, "Quiet");
    run(&mut app, 5.0);
    let mut quiet = done.to_vec();
    quiet.push("Quiet");
    quiet.sort();
    assert_eq!(tags(&mut app), quiet, "no Late, no AfterThrow, no Cancelled");
}

/// A weightless 30 kg ball that simulates physics.
fn ball(name: &str, x: f32) -> LevelObjectData {
    let mut ball = solid(Shape::Sphere { radius: 0.25 }, Transform::from_xyz(x, 2.0, 0.0));
    ball.name = name.into();
    ball.physics = Some(nos_engine::physics::PhysicsProp { gravity: 0.0, mass: 30.0, ..default() });
    ball
}

/// Attaching to a model's point, showing and hiding, physics on and off, from C++.
#[test]
fn cpp_attaches_hides_and_switches_physics() {
    let mut app = test_app_with(60.0, GamePlugin);
    app.add_cpp_game(carrier_test_classes);
    // A model whose file isn't there: these are its parts.
    let model = ObjectKind::Model { path: "Robot.glb".into(), animated: false, autoplay: None };
    let robot = spawn_object(app.world_mut(), &LevelObjectData::new("Robot", Transform::from_xyz(1.0, 0.0, 0.0), model));
    let world = app.world_mut();
    let mut part = |name: &str, of: Entity, y: f32| {
        world.spawn((Name::new(name.to_owned()), Transform::from_xyz(0.0, y, 0.0), Visibility::default(), ChildOf(of))).id()
    };
    let arm = part("Arm", robot, 1.0);
    let hand = part("Hand", arm, 0.5);
    part(&"x".repeat(80), hand, 0.1);
    // A point kept with the model, as one made in the Model tab.
    let hook = ModelPoint { name: "Hook".into(), on: "Hand".into(), at: [0.0, 0.2, 0.0], ..default() };
    points_changed(app.world_mut(), "Robot.glb", &[hook]);
    spawn_object(app.world_mut(), &LevelObjectData { physics: Some(default()), ..ball("Ball", 9.0) });
    let lamp = LevelObjectData { name: "Lamp".into(), ..solid(Shape::Cuboid { size: [0.2; 3] }, Transform::from_xyz(1.0, 3.0, 2.0)) };
    spawn_object(app.world_mut(), &lamp);
    let fields = [("robot", "\"Robot\""), ("ball", "\"Ball\""), ("lamp", "\"Lamp\"")];
    let carrier = LevelObjectData::new("Carrier", Transform::IDENTITY, ObjectKind::Empty).with_actor(actor("Carrier", &fields));
    let carrier = spawn_object(app.world_mut(), &carrier);

    // The arm moves on: the ball with it, the lamp with the robot only.
    run(&mut app, 0.1);
    app.world_mut().get_mut::<Transform>(arm).unwrap().rotation = Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2);
    app.update();
    let held = world_position(&mut app, "Ball");
    assert!(held.abs_diff_eq(Vec3::new(1.0, 0.5, -0.5), 0.001), "{held}");
    assert!(world_position(&mut app, "Lamp").abs_diff_eq(Vec3::new(1.0, 3.0, 2.0), 0.001));
    run(&mut app, 0.8);
    let tags = app.world().get::<nos_engine::level::Tags>(carrier).map(|t| t.0.clone()).unwrap_or_default();
    assert_eq!(tags, ["Points", "HandAt", "HookAt", "NoFoot", "Attached", "HiddenAlone", "ShownAll", "SimulatedAgain", "Switched"]);
    // Let go of for 0.2 s, then still; the lamp falls from where it stood.
    let (ball, lamp) = (world_position(&mut app, "Ball"), world_position(&mut app, "Lamp"));
    assert!(ball.y < 0.45 && lamp.y < 2.95, "{ball} {lamp}");
    run(&mut app, 0.2);
    assert_eq!(world_position(&mut app, "Ball"), ball);
    assert!(world_position(&mut app, "Lamp").y < lamp.y);

    stop(&mut app);
    assert_eq!(world_position(&mut app, "Ball"), Vec3::new(9.0, 2.0, 0.0));
    assert_eq!(world_position(&mut app, "Lamp"), Vec3::new(1.0, 3.0, 2.0));
}

/// What's attached in the level, seen and let go of from C++: let go of until Stop,
/// which attaches it again.
#[test]
fn cpp_sees_and_lets_go_of_whats_attached_in_the_level() {
    let mut app = test_app_with(60.0, GamePlugin);
    app.add_cpp_game(attach_reader_test_classes);
    let shelf = LevelObjectData { name: "Shelf".into(), ..solid(Shape::Cuboid { size: [1.0, 0.1, 0.4] }, Transform::from_xyz(2.0, 1.0, 0.0)) };
    let shelf = spawn_object(app.world_mut(), &shelf);
    let book = solid(Shape::Cuboid { size: [0.2; 3] }, Transform::from_xyz(0.0, 0.15, 0.0));
    let book = LevelObjectData { name: "Book".into(), attach: Some(nos_engine::level::LevelAttach::to("Shelf")), ..book };
    let book = spawn_object(app.world_mut(), &book);
    let fields = [("shelf", "\"Shelf\""), ("book", "\"Book\"")];
    let reader = spawn_object(app.world_mut(), &LevelObjectData::new("Reader", Transform::IDENTITY, ObjectKind::Empty).with_actor(actor("AttachReader", &fields)));
    run(&mut app, 0.4);
    let tags = app.world().get::<nos_engine::level::Tags>(reader).map(|t| t.0.clone()).unwrap_or_default();
    assert_eq!(tags, ["Seen", "LetGo", "StaysLetGo"]);
    assert!(world_position(&mut app, "Book").abs_diff_eq(Vec3::new(2.0, 1.15, 0.0), 0.001));
    stop(&mut app);
    app.update();
    assert_eq!(app.world().get::<ChildOf>(book).map(ChildOf::parent), Some(shelf), "attached again on Stop");
    assert_eq!(app.world().get::<Transform>(book).unwrap().translation, Vec3::new(0.0, 0.15, 0.0));
}

#[test]
fn cpp_forces_push_what_simulates_physics() {
    let mut app = test_app_with(60.0, GamePlugin);
    app.add_cpp_game(pusher_test_classes);
    let names = ["Kicked", "Aside", "Pushed", "Spun", "Set"];
    for (i, name) in names.iter().enumerate() {
        spawn_object(app.world_mut(), &ball(name, i as f32 * 3.0));
    }
    let statue = LevelObjectData { name: "Statue".into(), ..solid(Shape::Cuboid { size: [0.5; 3] }, Transform::from_xyz(0.0, 2.0, 5.0)) };
    spawn_object(app.world_mut(), &statue);
    let fields: Vec<_> = names.iter().map(|n| (n.to_lowercase(), format!("\"{n}\""))).chain([("statue".into(), "\"Statue\"".into())]).collect();
    let fields: Vec<_> = fields.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let pusher = LevelObjectData::new("Pusher", Transform::IDENTITY, ObjectKind::Empty).with_actor(actor("Pusher", &fields));
    let pusher = spawn_object(app.world_mut(), &pusher);
    // Its pushes are over after 70 frames.
    run(&mut app, 1.5);
    let mut tags = app.world().get::<nos_engine::level::Tags>(pusher).map(|t| t.0.clone()).unwrap_or_default();
    tags.sort();
    assert_eq!(tags, ["Simulates", "StatueDoesnt", "StatueRefused", "VelocityRead"]);

    // How fast each goes now, from where it is half a second apart.
    let placed = |app: &mut App| -> Vec<Transform> { names.iter().map(|n| transform_of(app, n)).collect() };
    let before = placed(&mut app);
    run(&mut app, 0.5);
    let after = placed(&mut app);
    let speed = |i: usize| (after[i].translation - before[i].translation) / 0.5;
    let close = |a: Vec3, b: Vec3| a.abs_diff_eq(b, 0.05);
    assert!(close(speed(0), Vec3::new(2.0, 0.0, 0.0)), "60 N s on 30 kg: {}", speed(0));
    assert!(close(speed(1), Vec3::new(0.0, 0.0, -1.0)), "{}", speed(1));
    assert!(close(speed(2), Vec3::new(1.0, 0.0, 0.0)), "30 N for a second on 30 kg: {}", speed(2));
    assert!(close(speed(3), Vec3::ZERO), "torque only turns: {}", speed(3));
    assert!(close(speed(4), Vec3::new(0.0, 1.0, 0.0)), "{}", speed(4));
    // Turned 1.5 rad in the half second (3 rad/s about +Y); the one hit aside
    // about +Y too (its +X side pushed to -Z).
    let (axis, angle) = (after[3].rotation * before[3].rotation.inverse()).to_axis_angle();
    assert!(axis.abs_diff_eq(Vec3::Y, 0.01) && (angle - 1.5).abs() < 0.08, "{axis} {angle}");
    // Spinning fast (10 rad/s): over one frame, not to go round more than half a turn.
    let before = transform_of(&mut app, "Aside").rotation;
    app.update();
    let (axis, _) = (transform_of(&mut app, "Aside").rotation * before.inverse()).to_axis_angle();
    assert!(axis.abs_diff_eq(Vec3::Y, 0.01), "{axis}");
    assert_eq!(transform_of(&mut app, "Statue").translation, Vec3::new(0.0, 2.0, 5.0), "didn't move");
}

#[test]
fn cpp_hits_tell_both_sides_once() {
    let mut app = test_app_with(60.0, GamePlugin);
    app.add_cpp_game(hit_probe_test_classes);
    // Each told what the other is made of: a floor of wood, a ball of rubber.
    let (wood, rubber) = ("Physics/Wood.physmat.ron", "Physics/Rubber.physmat.ron");
    let made_of = [(wood, "(surface: \"Wood\")"), (rubber, "(friction: 1.0, surface: \"Rubber\")")];
    let made_of = made_of.iter().map(|(path, text)| ((*path).to_owned(), (*text).to_owned())).collect();
    app.world_mut().resource_mut::<nos_engine::actor::DataAssets>().read_instead(made_of);
    // A 10 kg ball dropped from 1 m (its bottom) lands at 4.43 m/s: about 44 N s.
    let probe = |expected: &str, surface: &str, material: &str| {
        let (surface, material) = (format!("{surface:?}"), format!("{material:?}"));
        actor("HitProbe", &[("expected", expected), ("min_impulse", "38.0"), ("max_impulse", "51.0"), ("surface", &surface), ("material", &material)])
    };
    let mut floor = LevelObjectData { name: "Floor".into(), ..floor() }.with_actor(probe("\"Ball\"", "Rubber", rubber));
    floor.collision.physics_material = wood.into();
    let floor = spawn_object(app.world_mut(), &floor);
    let mut ball = solid(Shape::Sphere { radius: 0.25 }, Transform::from_xyz(0.0, 1.25, 0.0));
    ball.name = "Ball".into();
    ball.physics = Some(nos_engine::physics::PhysicsProp { mass: 10.0, ..default() });
    ball.collision.physics_material = rubber.into();
    let ball = spawn_object(app.world_mut(), &ball.with_actor(probe("\"Floor\"", "Wood", wood)));
    run(&mut app, 2.0);
    let tags = |app: &App, e: Entity| {
        let mut tags = app.world().get::<nos_engine::level::Tags>(e).map(|t| t.0.clone()).unwrap_or_default();
        tags.sort();
        tags
    };
    let told = ["AtGround", "Expected", "Hard", "Hit", "OnOther", "OtherMaterial", "OtherSurface"];
    assert_eq!(tags(&app, ball), [&told[..], &["Up"]].concat());
    assert_eq!(tags(&app, floor), [&told[..1], &["Down"], &told[1..]].concat());
}

/// A character's floor from C++: the Rug it stands on, of carpet, none in the air and
/// the Rug again once it lands; another character's floor, of none; none for what
/// isn't a character.
#[test]
fn cpp_characters_tell_the_floor_they_stand_on() {
    let mut app = test_app_with(60.0, GamePlugin);
    app.add_cpp_game(floor_probe_test_classes);
    let carpet = [("Physics/Carpet.physmat.ron".to_owned(), "(friction: 0.9, surface: \"Carpet\")".to_owned())];
    app.world_mut().resource_mut::<nos_engine::actor::DataAssets>().read_instead(carpet.into_iter().collect());
    spawn_object(app.world_mut(), &LevelObjectData { name: "Floor".into(), ..floor() });
    let mut rug = solid(Shape::Cuboid { size: [3.0, 0.1, 3.0] }, Transform::from_xyz(0.0, 0.05, 0.0));
    rug.name = "Rug".into();
    rug.collision.physics_material = "Physics/Carpet.physmat.ron".into();
    spawn_object(app.world_mut(), &rug);
    let probe = LevelObjectData::new("Probe", Transform::from_xyz(0.0, 0.1, 0.0), ObjectKind::Mannequin).with_actor(actor("FloorProbe", &[]));
    let probe = spawn_object(app.world_mut(), &probe);
    // The player: a character with no class of its own.
    spawn_object(app.world_mut(), &LevelObjectData::new("Other", Transform::from_xyz(4.0, 0.0, 0.0), ObjectKind::Player));
    run(&mut app, 2.0);
    let mut tags = app.world().get::<nos_engine::level::Tags>(probe).map(|t| t.0.clone()).unwrap_or_default();
    tags.sort();
    assert_eq!(tags, ["BackOnCarpet", "InAir", "OnCarpet", "OtherOnDefault", "RugNoCharacter"]);
}

/// The Apartment's floors are made of its physics materials (Collision > Physics Material),
/// so a character standing in each room is told its surface: the living room's wood, the
/// kitchen's tile, the bedroom's carpet, the storage room's concrete (what part 3's
/// footsteps follow).
#[test]
fn the_apartments_floors_tell_their_surfaces() {
    let level = Level::load(&level_path("Apartment")).unwrap();
    let mut app = test_app_with(60.0, GamePlugin);
    app.add_cpp_game(surface_probe_test_classes);
    let rooms = [("Floor: Living", "Wood"), ("Floor: Kitchen", "Tile"), ("Floor: Bedroom", "Carpet"), ("Floor: Storage", "Concrete")];
    let mut probes = Vec::new();
    for (name, surface) in rooms {
        let floor = level.objects.iter().find(|o| o.name == name).unwrap_or_else(|| panic!("{name}"));
        assert_eq!(floor.collision.physics_material, format!("Physics/{surface}.physmat.ron"), "{name}");
        spawn_object(app.world_mut(), floor);
        let at = Vec3::from(floor.transform.translation) + Vec3::Y * 0.15;
        let probe = LevelObjectData::new(format!("Probe {surface}"), Transform::from_translation(at), ObjectKind::Mannequin).with_actor(actor("SurfaceProbe", &[]));
        probes.push((spawn_object(app.world_mut(), &probe), surface));
    }
    run(&mut app, 1.0);
    for (probe, surface) in probes {
        let tags = app.world().get::<nos_engine::level::Tags>(probe).map(|t| t.0.clone()).unwrap_or_default();
        assert_eq!(tags, [format!("On{surface}")], "on the {surface} floor");
    }
}

#[test]
fn cpp_volumes_from_code_tell_what_comes_and_goes() {
    let mut app = test_app_with(60.0, GamePlugin);
    app.add_cpp_game(gatekeeper_test_classes);
    spawn_object(app.world_mut(), &floor());
    let keeper = LevelObjectData::new("Gatekeeper", Transform::IDENTITY, ObjectKind::Empty).with_actor(actor("Gatekeeper", &[]));
    let keeper = spawn_object(app.world_mut(), &keeper);
    let block = |name: &str, tag: &str, at: Vec3| LevelObjectData {
        name: name.into(),
        tags: if tag.is_empty() { vec![] } else { vec![tag.into()] },
        ..solid(Shape::Cuboid { size: [0.3; 3] }, Transform::from_translation(at))
    };
    let away = |x: f32| Vec3::new(x, 1.0, 5.0);
    let a = spawn_object(app.world_mut(), &block("A", "Thing", away(0.0)));
    let b = spawn_object(app.world_mut(), &block("B", "Thing.Small", away(2.0)));
    let plain = spawn_object(app.world_mut(), &block("Plain", "", Vec3::new(0.0, 1.0, 0.4)));
    let tags = |app: &App, e: Entity| {
        let mut tags = app.world().get::<nos_engine::level::Tags>(e).map(|t| t.0.clone()).unwrap_or_default();
        tags.sort();
        tags
    };
    let put = |app: &mut App, e: Entity, at: Vec3| app.world_mut().get_mut::<Transform>(e).unwrap().translation = at;
    run(&mut app, 0.5);
    assert!(app.world().get::<CollisionVolume>(keeper).is_some(), "physics.set_volume from C++");
    assert!(tags(&app, keeper).is_empty() && tags(&app, plain).is_empty(), "only tagged Thing counts");

    put(&mut app, a, Vec3::new(0.0, 1.0, -0.4));
    run(&mut app, 0.2);
    assert_eq!(tags(&app, a), ["Inside", "Thing"]);
    assert_eq!(tags(&app, keeper), ["Count1", "Knows"]);

    put(&mut app, a, away(0.0));
    run(&mut app, 0.2);
    assert_eq!(tags(&app, a), ["Thing"]);
    assert_eq!(tags(&app, keeper), ["Count1", "Empty", "Knows", "Left"]);

    // Two at once, told one at a time (Count1, then Count2): it takes its
    // volume away, and both leave.
    app.world_mut().get_mut::<nos_engine::level::Tags>(keeper).unwrap().0.clear();
    put(&mut app, a, Vec3::new(0.0, 1.0, -0.4));
    put(&mut app, b, Vec3::new(0.4, 1.0, 0.0));
    run(&mut app, 0.3);
    assert_eq!(tags(&app, keeper), ["Count1", "Count2", "Empty", "Knows", "Left"]);
    assert_eq!((tags(&app, a), tags(&app, b)), (vec!["Thing".to_string()], vec!["Thing.Small".to_string()]));
    assert!(app.world().get::<CollisionVolume>(keeper).is_none(), "physics.remove_volume from C++");

    stop(&mut app);
    assert!(app.world().get::<CollisionVolume>(keeper).is_none(), "none in the level");
}

#[test]
fn cpp_widgets_are_made_changed_and_clicked_from_code() {
    use nos_engine::widget::{
        Align, Anchor, ElementKind, ElementOf, Length, Shadow, ScreenRoot, TextLook, WidgetElement, WidgetEvent,
        WidgetPlugin, WidgetSays,
    };
    let mut app = test_app_with(60.0, (GamePlugin, WidgetPlugin));
    app.add_cpp_game(hud_test_classes);
    let hud = LevelObjectData::new("Hud", Transform::IDENTITY, ObjectKind::Empty).with_actor(actor("Hud", &[]));
    let hud = spawn_object(app.world_mut(), &hud);
    run(&mut app, 0.1);
    let tags = |app: &App| {
        let mut tags = app.world().get::<nos_engine::level::Tags>(hud).map(|t| t.0.clone()).unwrap_or_default();
        tags.sort();
        tags
    };
    assert_eq!(tags(&app), ["Found", "Made", "TextHoldsNothing"]);
    let element = |app: &mut App, name: &str| {
        let mut query = app.world_mut().query::<(Entity, &WidgetElement)>();
        query.iter(app.world()).find(|(_, e)| e.0.name == name).map(|(e, w)| (e, w.0.clone()))
    };

    // What C++ set, as the engine keeps it.
    let (title, text) = element(&mut app, "Title").unwrap();
    let root = app.world().get::<ElementOf>(title).unwrap().0;
    assert_eq!(app.world().get::<ScreenRoot>(root), Some(&ScreenRoot { z_order: 2 }));
    let look = TextLook {
        text: "Hello".into(),
        size: 24.0,
        colour: [1.0, 0.2, 0.2, 1.0],
        shadow: Some(Shadow { offset: [1.0, 1.0], colour: [0.0, 0.0, 0.0, 0.8] }),
        align: Align::End,
        ..TextLook::default()
    };
    assert_eq!(text.kind, ElementKind::Text(look));
    assert_eq!((text.layout.anchor, text.layout.offset), (Anchor::Top, [0.0, 20.0]));
    let (menu, column) = element(&mut app, "Menu").unwrap();
    assert_eq!((column.kind, column.layout.anchor), (ElementKind::VerticalBox { gap: 6.0 }, Anchor::Centre));
    let (ok, button) = element(&mut app, "Ok").unwrap();
    assert_eq!(button.layout.padding, [8.0, 4.0, 8.0, 4.0]);
    assert_eq!((button.layout.align_h, button.layout.align_v), (Align::Centre, Align::Start));
    let (_, bar) = element(&mut app, "Bar").unwrap();
    assert!(matches!(bar.kind, ElementKind::ProgressBar { value: 0.5, .. }));
    assert_eq!((bar.layout.width, bar.layout.height), (Length::Px(100.0), Length::Px(8.0)));
    assert!(matches!(element(&mut app, "Keys").unwrap().1.kind, ElementKind::Grid { columns: 3, .. }));
    let (_, dot) = element(&mut app, "Dot").unwrap();
    assert!(!dot.visible && matches!(dot.kind, ElementKind::Image { ref path, .. } if path.is_empty()));
    assert!(element(&mut app, "Inside").is_none());

    // Clicks call the C++ function given for the button.
    let click = |app: &mut App, element: Entity| {
        let says = WidgetSays::Clicked;
        app.world_mut().send_event(WidgetEvent { widget: root, part: "Ok".into(), says, element: Some(element) });
        run(app, 0.05);
    };
    let (mute, _) = element(&mut app, "Mute").unwrap();
    click(&mut app, mute);
    assert!(!tags(&app).contains(&"Muted".to_string()), "an empty function took the click function off");
    click(&mut app, ok);
    assert!(tags(&app).contains(&"Clicked1".to_string()));
    assert_eq!(element(&mut app, "Title").unwrap().1.kind, ElementKind::Text(TextLook { text: "Clicked 1".into(), ..look_of(&text) }));
    click(&mut app, ok);
    assert!(tags(&app).contains(&"Clicked2".to_string()));
    assert!(app.world().get_entity(menu).is_err() && app.world().get_entity(ok).is_err(), "removed with what's in it");

    stop(&mut app);
    assert!(app.world().get_entity(root).is_err(), "gone when play stops");
}

#[test]
fn hands_press_a_panels_button_with_e() {
    use nos_engine::{
        cctv::{CctvPlugin, Lens, SecurityCamera},
        widget::{CameraRoot, PanelRoot, ShownWidget, WidgetPanel, WidgetPart, WidgetPlugin},
    };
    let mut app = game_app((GamePlugin, WidgetPlugin, CctvPlugin));
    app.add_cpp_game(panel_probe_test_classes);
    app.world_mut().spawn(player_camera());
    // 2 m wide and high, 1.5 m in front of the player, from the floor up: the
    // eyes look at it 1.6 m up, 20 of its 100 pixels from the top.
    let settings = PlacedWidget { size: [2.0, 2.0], lines: 100, ..default() };
    let panel = LevelObjectData::new("Panel", Transform::from_xyz(0.0, 0.0, -1.5), ObjectKind::Panel(settings))
        .with_actor(actor("PanelProbe", &[("camera", "\"Cam\"")]));
    let cam = LevelObjectData::new("Cam", Transform::from_xyz(3.0, 2.0, 0.0), ObjectKind::Camera(SecurityCamera::default()));
    for object in [floor(), player(Vec3::ZERO), hands(), cam] {
        spawn_object(app.world_mut(), &object);
    }
    let panel = spawn_object(app.world_mut(), &panel);
    run(&mut app, 0.3);
    let tags = |app: &App| {
        let mut tags = app.world().get::<nos_engine::level::Tags>(panel).map(|t| t.0.clone()).unwrap_or_default();
        tags.sort();
        tags
    };
    assert_eq!(tags(&app), ["CameraIsNoPanel", "OnCamera", "OnPanel", "PanelIsNoCamera"]);

    // Drawn on the panel's picture and over the camera's.
    let child = |app: &mut App, of: &str, wanted: fn(&App, Entity) -> bool| {
        let mut query = app.world_mut().query::<(&Name, &Children)>();
        let children: Vec<Entity> = query.iter(app.world()).find(|(n, _)| n.as_str() == of).unwrap().1.iter().collect();
        children.into_iter().find(|c| wanted(app, *c)).unwrap()
    };
    let panel_camera = child(&mut app, "Panel", |app, c| app.world().get::<WidgetPanel>(c).is_some());
    let lens = child(&mut app, "Cam", |app, c| app.world().get::<Lens>(c).is_some());
    let mut roots = app.world_mut().query::<(&ShownWidget, Option<&PanelRoot>, Option<&CameraRoot>)>();
    let mut drawn: Vec<_> = roots.iter(app.world()).map(|(s, p, c)| (s.camera, p.is_some(), c.is_some())).collect();
    drawn.sort();
    let mut wanted = vec![(panel_camera, true, false), (lens, false, true)];
    wanted.sort();
    assert_eq!(drawn, wanted);

    // Where layout would put the button (Bevy's UI layout doesn't run here):
    // over the whole panel.
    let mut parts = app.world_mut().query::<(Entity, &WidgetPart)>();
    let button = parts.iter(app.world()).find(|(_, p)| p.name == "Press").unwrap().0;
    let centre = Vec2::new(50.0, 50.0);
    app.world_mut().entity_mut(button).insert((
        bevy::ui::ComputedNode { size: Vec2::splat(100.0), stack_index: 1, ..bevy::ui::ComputedNode::DEFAULT },
        Transform::from_translation(centre.extend(0.0)),
        GlobalTransform::from_translation(centre.extend(0.0)),
        InheritedVisibility::VISIBLE,
    ));
    tap(&mut app, KeyCode::KeyE);
    run(&mut app, 0.1);
    assert!(tags(&app).contains(&"Clicked1".to_string()), "E pressed the button: {:?}", tags(&app));
    assert_eq!(prompt(&mut app), "", "no prompt over a panel");

    // Looking away from it, E presses nothing.
    let mut query = app.world_mut().query_filtered::<&mut Pawn, With<PlayerController>>();
    query.single_mut(app.world_mut()).unwrap().yaw = std::f32::consts::PI;
    run(&mut app, 0.1);
    tap(&mut app, KeyCode::KeyE);
    run(&mut app, 0.1);
    assert!(!tags(&app).contains(&"Clicked2".to_string()));
    stop(&mut app);
}

#[test]
fn cpp_controls_looks_and_animations_from_code() {
    use nos_engine::widget::{
        Change, Ease, ElementAnimations, ElementKind, TextCommit, WidgetElement, WidgetEvent, WidgetPlugin, WidgetSays, WidgetValue,
    };
    let mut app = test_app_with(60.0, (GamePlugin, WidgetPlugin));
    app.add_cpp_game(controls_test_classes);
    let data = LevelObjectData::new("Controls", Transform::IDENTITY, ObjectKind::Empty).with_actor(actor("Controls", &[]));
    let controls = spawn_object(app.world_mut(), &data);
    app.update();
    let tags = |app: &App| {
        let mut tags = app.world().get::<nos_engine::level::Tags>(controls).map(|t| t.0.clone()).unwrap_or_default();
        tags.sort();
        tags
    };
    assert_eq!(tags(&app), ["Animating", "Checked", "LongText", "Stopped", "Text", "Value7"]);
    let element = |app: &mut App, name: &str| {
        let mut query = app.world_mut().query::<(Entity, &WidgetElement)>();
        query.iter(app.world()).find(|(_, e)| e.0.name == name).map(|(e, w)| (e, w.0.clone())).unwrap()
    };

    // Looks, as the engine keeps them.
    let (title, text) = element(&mut app, "Title");
    let look = look_of(&text);
    assert_eq!((look.outline, look.outline_size), (Some([0.0, 0.0, 0.0, 1.0]), 2.0));
    assert_eq!(text.translation, [10.0, 0.0]);
    let (frame, border) = element(&mut app, "Frame");
    assert!(matches!(border.kind, ElementKind::Border { edge_width: 2.0, corners: 4.0, edge: [1.0, 1.0, 1.0, 1.0], .. }));
    assert_eq!(border.opacity, 0.5);
    let (ok, button) = element(&mut app, "Ok");
    let ElementKind::Button(look) = button.kind else { panic!("a button") };
    assert_eq!((look.normal, look.hovered, look.pressed), ([0.1, 0.1, 0.1, 1.0], [0.5, 0.5, 0.5, 1.0], [0.0, 0.0, 0.0, 1.0]));

    // What plays: the title's fade and the frame's move, eased as C++ said; not the stopped blink.
    let playing = |app: &App, e: Entity| -> Vec<(Change, Ease, f32)> {
        app.world().get::<ElementAnimations>(e).map(|a| a.changes().map(|(c, e, l)| (c.clone(), e, l)).collect()).unwrap_or_default()
    };
    assert_eq!(playing(&app, title), [(Change::Fade { from: 1.0, to: 0.0 }, Ease::Out, 2.0)]);
    assert_eq!(playing(&app, frame), [(Change::Move { from: [0.0, 0.0], to: [0.0, 40.0] }, Ease::InOut, 1.0)]);
    assert!(playing(&app, ok).is_empty());

    // The controls, as C++ set them.
    let (check, check_box) = element(&mut app, "Subtitles");
    assert!(matches!(check_box.kind, ElementKind::CheckBox(ref l) if l.checked));
    let (volume, slider) = element(&mut app, "Volume");
    assert!(matches!(slider.kind, ElementKind::Slider(ref l) if (l.min, l.max, l.step, l.value) == (0.0, 10.0, 1.0, 7.0)));
    let (name, text_box) = element(&mut app, "Name");
    assert!(matches!(text_box.kind, ElementKind::TextBox(ref l) if l.hint == "YOUR NAME" && l.max_length == 4 && l.text.text == "ANN"));

    // The player changes them: the C++ functions are called with it, and read it back.
    let used = |app: &mut App, element: Entity, says: WidgetSays| {
        app.world_mut().send_event(WidgetEvent { widget: Entity::PLACEHOLDER, part: String::new(), says, element: Some(element) });
        app.update();
    };
    used(&mut app, check, WidgetSays::Changed(WidgetValue::Checked(false)));
    used(&mut app, volume, WidgetSays::Changed(WidgetValue::Number(3.0)));
    used(&mut app, name, WidgetSays::Changed(WidgetValue::Text("ANNA".into())));
    used(&mut app, name, WidgetSays::Committed("ANNA".into(), TextCommit::Enter));
    used(&mut app, name, WidgetSays::Committed("ANNA".into(), TextCommit::Escape));
    used(&mut app, name, WidgetSays::Committed("ANNA".into(), TextCommit::FocusLost));
    used(&mut app, name, WidgetSays::Changed(WidgetValue::Checked(true))); // not what a text box says
    let heard: Vec<String> =
        tags(&app).into_iter().filter(|t| ["Unticked", "Moved", "Typed", "Sent", "Wrong"].iter().any(|w| t.starts_with(w))).collect();
    assert_eq!(heard, ["Moved3", "SentANNAEnter", "SentANNAEscape", "SentANNAFocusLost", "TypedANNA/ANNA", "UntickedKept"]);
    stop(&mut app);
}

fn look_of(element: &nos_engine::widget::Element) -> nos_engine::widget::TextLook {
    match &element.kind {
        nos_engine::widget::ElementKind::Text(look) => look.clone(),
        other => panic!("not text: {other:?}"),
    }
}

/// `components.get`: an object's class read by another's, as it is or as what it's
/// built on; nothing for what has none or one of another library.
#[test]
fn cpp_classes_read_each_other() {
    let mut app = test_app_with(60.0, GamePlugin);
    app.add_cpp_game(class_reader_test_classes);
    let empty = |name: &str| LevelObjectData::new(name, Transform::IDENTITY, ObjectKind::Empty);
    let fields = [("of", "\"Sign\""), ("plain", "\"Plain\""), ("foreign", "\"Door\"")];
    let reader = spawn_object(app.world_mut(), &empty("Reader").with_actor(actor("ClassReader", &fields)));
    spawn_object(app.world_mut(), &empty("Sign").with_actor(actor("Labelled", &[("words", "\"Keep out\"")])));
    spawn_object(app.world_mut(), &empty("Plain"));
    // Of the Apartment's library; the reader's class is built into this program.
    spawn_object(app.world_mut(), &door(&[]));
    run(&mut app, 0.2);
    let tags = app.world().get::<nos_engine::level::Tags>(reader).map(|t| t.0.clone()).unwrap_or_default();
    assert_eq!(tags, ["Read Keep out 8", "AsLabel", "NotReader", "NoClass", "Gone", "Foreign", "NoEngine"]);
}

#[test]
fn cpp_groups_still_work_after_events_nest() {
    let mut app = test_app_with(60.0, GamePlugin);
    app.add_cpp_game(nesting_test_classes);
    let nesting = |name: &str, other: &str, first: bool| {
        let fields = [("other", format!("\"{other}\"")), ("first", first.to_string())];
        let fields: Vec<(&str, &str)> = fields.iter().map(|(k, v)| (*k, v.as_str())).collect();
        LevelObjectData::new(name, Transform::IDENTITY, ObjectKind::Empty).with_actor(actor("Nesting", &fields))
    };
    let a = spawn_object(app.world_mut(), &nesting("A", "B", true));
    spawn_object(app.world_mut(), &nesting("B", "A", false));
    run(&mut app, 0.3);
    // A's on_tick removed B, B's on_end removed A, so A's on_end ran inside A's
    // on_tick; the rest of A's on_tick could still reach the engine.
    let tags = app.world().get::<nos_engine::level::Tags>(a).map(|t| t.0.clone()).unwrap_or_default();
    assert_eq!(tags, ["StillLinked"]);
}

#[test]
fn everything_in_the_apartment_exists() {
    let mut level = Level::load(&level_path("Apartment")).unwrap();
    for object in &mut level.objects {
        let name = object.name.clone();
        for path in object.asset_paths_mut() {
            // Fields can hold other text, such as the name of an object.
            if path.contains('/') {
                assert!(asset_root().join(&*path).exists(), "{name} uses {path}");
            }
        }
    }
}

/// The test level as saved by the editor. Models don't load here, so this is
/// about the walls, doors and classes.
#[test]
fn apartment_plays() {
    let mut level = Level::load(&level_path("Apartment")).unwrap();
    let mut app = app(&[]);
    // (Its clock's model is animated.)
    app.init_asset::<bevy::gltf::Gltf>();
    let unknown: Vec<_> = {
        let classes = &app.world().resource::<ActorRegistry>().0;
        let actors = level.objects.iter().filter_map(|o| o.actor.as_ref());
        actors.filter(|a| !classes.contains_key(&a.class)).map(|a| a.class.clone()).collect()
    };
    assert!(unknown.is_empty(), "classes that don't exist: {unknown:?}");

    // Start in the kitchen, facing the storage room's door.
    for object in &mut level.objects {
        if object.name == "Player" {
            let facing = Quat::from_rotation_y(-90f32.to_radians());
            object.transform = (&Transform::from_xyz(-0.2, 0.0, -3.0).with_rotation(facing)).into();
        }
    }
    app.init_resource::<nos_engine::bake::BakeCountdown>()
        .init_resource::<CurrentLevel>();
    replace_level(app.world_mut(), &level);
    run(&mut app, 11.0); // models that can't load are given up on after 10 s
    let closed = position(&mut app, "Storage Door");
    let stalker = position(&mut app, "Stalker");
    tap(&mut app, KeyCode::KeyE);
    run(&mut app, 1.0);
    assert!(position(&mut app, "Storage Door").distance(closed) > 0.4, "opens");

    walk(&mut app, 0.9);
    let player = position(&mut app, "Player");
    assert!(player.x > 1.7 && player.y.abs() < 0.05, "went in: {player}");
    run(&mut app, 2.0);
    assert!(position(&mut app, "Storage Door").distance(closed) < 0.01, "slams shut");
    assert!(position(&mut app, "Stalker").distance(stalker) < 0.1, "still asleep");
    run(&mut app, 2.0);
    let moved = position(&mut app, "Stalker").distance(stalker);
    assert!(moved > 0.3, "awake: {moved}");

    stop(&mut app);
    let after = collect_level(app.world_mut(), "").objects;
    assert_eq!(after.len(), level.objects.len());
    for (after, before) in after.iter().zip(&level.objects) {
        // Loading normalises rotations, which can change the last digit.
        let (a, b): (Transform, Transform) = ((&after.transform).into(), (&before.transform).into());
        assert!(a.translation.distance(b.translation) < 1e-4, "{} moved", after.name);
        assert!(a.rotation.angle_between(b.rotation) < 1e-2, "{} turned", after.name);
        assert_eq!((&after.kind, &after.actor), (&before.kind, &before.actor));
        assert_eq!(after.footsteps, before.footsteps);
    }
}

/// The Apartment as saved, as `apartment_plays`, but the player runs into the storage
/// room: their running steps wake the Stalker asleep there at once (its hearing, its
/// class's defaults), before the room's zone would, while walking in (`apartment_plays`)
/// it sleeps until the zone wakes it.
#[test]
fn apartment_stalker_wakes_to_the_player_running_in() {
    let mut level = Level::load(&level_path("Apartment")).unwrap();
    let mut app = app(&[]);
    app.init_asset::<bevy::gltf::Gltf>();
    for object in &mut level.objects {
        if object.name == "Player" {
            let facing = Quat::from_rotation_y(-90f32.to_radians());
            object.transform = (&Transform::from_xyz(-0.2, 0.0, -3.0).with_rotation(facing)).into();
        }
    }
    app.init_resource::<nos_engine::bake::BakeCountdown>().init_resource::<CurrentLevel>();
    replace_level(app.world_mut(), &level);
    run(&mut app, 11.0);
    let stalker = position(&mut app, "Stalker");
    tap(&mut app, KeyCode::KeyE);
    run(&mut app, 1.0);
    assert!(position(&mut app, "Stalker").distance(stalker) < 0.1, "the door alone doesn't wake it");
    key(&mut app, KeyCode::ShiftLeft, ButtonState::Pressed);
    walk(&mut app, 0.6);
    key(&mut app, KeyCode::ShiftLeft, ButtonState::Released);
    run(&mut app, 1.0);
    let moved = position(&mut app, "Stalker").distance(stalker);
    assert!(moved > 0.3, "woken by the running steps: {moved}");
}

/// The tape's model from its own data file, shown in a widget and changed with every
/// function there is for one.
#[test]
fn cpp_widgets_show_the_tapes_model() {
    use nos_engine::widget::{ElementKind, ModelView, WidgetElement, WidgetPlugin};
    let mut app = test_app_with(60.0, (GamePlugin, WidgetPlugin));
    app.init_asset::<bevy::gltf::Gltf>();
    app.add_cpp_game(model_probe_test_classes);
    let probe = LevelObjectData::new("Probe", Transform::IDENTITY, ObjectKind::Empty).with_actor(actor("ModelProbe", &[]));
    let probe = spawn_object(app.world_mut(), &probe);
    run(&mut app, 0.5);
    let tags = app.world().get::<nos_engine::level::Tags>(probe).map(|t| t.0.clone()).unwrap_or_default();
    assert_eq!(tags, ["Turn 30 60 -170", "Added -170 50 -170", "Zoom 2", "NoModel"]);

    let view = |app: &mut App, name: &str| {
        let mut query = app.world_mut().query::<(&WidgetElement, &ModelView)>();
        let found = query.iter(app.world()).find(|(e, _)| e.0.name == name).map(|(e, v)| (e.0.kind.clone(), v.clone()));
        found.expect("made by the class")
    };
    let (kind, shown) = view(&mut app, "Shown");
    let tape = "Meshes/Living Room/Living Room Props/vhs_tape.glb";
    assert_eq!(shown.model, tape);
    assert_eq!((shown.seen_from, shown.lens), ([10.0, 20.0], 40.0));
    assert_eq!((shown.light_direction, shown.light_strength, shown.ambient), (Vec3::NEG_Y, 0.75, 0.125));
    assert_eq!(shown.light_colour.to_srgba(), Color::srgb(1.0, 0.5, 0.25).to_srgba());
    let ElementKind::Model(look) = kind else { panic!("{kind:?}") };
    assert_eq!((look.background, look.turning, look.zooming), ([0.0, 0.0, 0.0, 0.5], 1.0, 0.5));
    let (_, small) = view(&mut app, "Small");
    assert_eq!((small.model.as_str(), small.animation.as_str(), small.spin), (tape, "Open", 90.0));
    assert!((20.0..60.0).contains(&small.turn.x), "half a second of spinning: {}", small.turn);

    stop(&mut app);
    assert!(app.world_mut().query::<&ModelView>().iter(app.world()).next().is_none());
}

/// SoundProbe.cpp: a voice started from a time, faded and asked about, and a group's
/// volume set, from C++.
#[test]
fn cpp_plays_sounds_from_a_time_and_fades_voices_and_groups() {
    let mut app = test_app_with(60.0, GamePlugin);
    app.add_cpp_game(sound_probe_test_classes);
    let data = LevelObjectData::new("Probe", Transform::IDENTITY, ObjectKind::Empty).with_actor(actor("SoundProbe", &[]));
    let probe = spawn_object(app.world_mut(), &data);
    run(&mut app, 0.2);
    let mut voices = app.world_mut().query::<&nos_engine::sound::Voice>();
    let volume = voices.iter(app.world()).map(|v| v.volume()).next();
    assert!(volume.is_some_and(|v| v < 0.9), "on its way down: {volume:?}");
    assert_eq!(app.world().resource::<nos_engine::sound::SoundGroupLevels>().of("Music"), 0.5);
    run(&mut app, 1.0);
    let tags = app.world().get::<nos_engine::level::Tags>(probe).map(|t| t.0.clone()).unwrap_or_default();
    assert_eq!(tags, ["Played", "GroupSet", "Playing", "FromTwo", "Ended"]);
}

#[test]
fn cpp_classes_pause_the_game_and_tick_while_it_is() {
    let mut app = test_app_with(60.0, GamePlugin);
    app.add_cpp_game(pause_probe_test_classes);
    let [probe, other] = ["PauseProbe", "Bystander"].map(|class| {
        let data = LevelObjectData::new(class, Transform::IDENTITY, ObjectKind::Empty).with_actor(actor(class, &[]));
        spawn_object(app.world_mut(), &data)
    });
    let tags = |app: &App, e: Entity| {
        let mut tags = app.world().get::<nos_engine::level::Tags>(e).map(|t| t.0.clone()).unwrap_or_default();
        tags.sort();
        tags
    };
    run(&mut app, 0.4);
    assert_eq!(tags(&app, probe), ["Paused", "StartsUnpaused"]);
    run(&mut app, 1.0);
    assert_eq!(tags(&app, probe), ["GoesOn", "Paused", "StartsUnpaused", "TimeStands"]);
    assert_eq!(tags(&app, other), ["Ticks"]);
}

/// C++ sets and reads the level's gravity and time scale (what isn't a number
/// left out, 0 kept above), on_tick's seconds go with the time scale, and a C++
/// class that says nothing about falling out of the level is removed by
/// actor.hpp's own, until Stop, which also puts the level's rules back.
#[test]
fn cpp_classes_change_the_levels_rules_and_fall_out_of_it() {
    use nos_engine::world_rules::WorldRules;
    let mut app = test_app_with(60.0, GamePlugin);
    app.add_cpp_game(world_probe_test_classes);
    app.world_mut().resource_mut::<WorldRules>().kill_height = Some(-5.0);
    let data = LevelObjectData::new("Probe", Transform::IDENTITY, ObjectKind::Empty).with_actor(actor("WorldProbe", &[]));
    let probe = spawn_object(app.world_mut(), &data);
    let mut ball = solid(Shape::Sphere { radius: 0.25 }, Transform::from_xyz(0.0, 1.0, 0.0));
    ball.name = "Ball".into();
    ball.physics = Some(nos_engine::physics::PhysicsProp { mass: 10.0, ..default() });
    let ball = spawn_object(app.world_mut(), &ball.with_actor(actor("Faller", &[])));
    let tags = |app: &App| {
        let mut tags = app.world().get::<nos_engine::level::Tags>(probe).map(|t| t.0.clone()).unwrap_or_default();
        tags.sort();
        tags
    };
    let removed = |app: &App| app.world().get::<bevy::ecs::entity_disabling::Disabled>(ball).is_some();
    run(&mut app, 0.1);
    let rules = *app.world().resource::<WorldRules>();
    assert_eq!((rules.gravity, rules.time_scale), (Some(-20.0), 0.5));
    // 6 m at 20 m/s²: 0.8 s of the game's, 1.6 s at half speed.
    run(&mut app, 1.2);
    assert!(!removed(&app), "not yet: the game's time goes at half speed");
    run(&mut app, 1.5);
    assert!(removed(&app), "fell out of the level: removed");
    assert_eq!(
        tags(&app),
        ["EarthGravity", "GravitySet", "NanGravityLeftOut", "NanScaleLeftOut", "ScaleSet", "SlowSeconds", "ZeroKeptAbove"]
    );

    stop(&mut app);
    assert!(!removed(&app), "back on Stop");
    assert_eq!(*app.world().resource::<WorldRules>(), WorldRules { kill_height: Some(-5.0), ..default() });
}

/// The objects made for Level Settings > Game's rules and HUD classes, found from
/// C++ (world.game_rules, world.hud), the player given its class, all as play
/// started and gone on Stop.
#[test]
fn cpp_classes_find_the_levels_rules_and_hud() {
    use nos_engine::actor::game_classes::GameClasses;
    let mut app = test_app_with(60.0, GamePlugin);
    app.add_cpp_game(world_probe_test_classes);
    let probe = Some("GameProbe".to_owned());
    app.insert_resource(GameClasses { rules_class: probe.clone(), hud_class: probe, player_class: Some("PlayerCharacter".into()) });
    spawn_object(app.world_mut(), &floor());
    let player = spawn_object(app.world_mut(), &LevelObjectData::new("Player", Transform::IDENTITY, ObjectKind::Player));
    run(&mut app, 0.2);
    let probes = |app: &mut App| {
        let mut query = app.world_mut().query::<(&Name, &nos_engine::level::Tags)>();
        let mut found: Vec<Vec<String>> = query.iter(app.world()).filter(|(n, _)| n.as_str() == "GameProbe").map(|(_, t)| {
            let mut tags = t.0.clone();
            tags.sort();
            tags
        }).collect();
        found.sort();
        found
    };
    assert_eq!(
        probes(&mut app),
        [vec!["BothFound", "IsHud", "PlayerFound"], vec!["BothFound", "IsRules", "PlayerFound"]]
    );
    let class = |app: &App| app.world().get::<ActorData>(player).map(|a| a.class.clone());
    assert_eq!(class(&app).as_deref(), Some("PlayerCharacter"));

    stop(&mut app);
    assert!(probes(&mut app).is_empty(), "gone on Stop");
    assert_eq!(class(&app), None, "the Player as placed");
}

/// The Apartment's player and HUD are its Level Settings > Game classes
/// (PlayerCharacter, Hands), not placed: as play starts its Player is a
/// PlayerCharacter and Hands' crosshair and prompt are over the view.
#[test]
fn the_apartments_player_and_hud_are_its_game_classes() {
    use nos_engine::actor::game_classes::GameClasses;
    let level = Level::load(&level_path("Apartment")).unwrap();
    let want = GameClasses { player_class: Some("PlayerCharacter".into()), hud_class: Some("Hands".into()), rules_class: None };
    assert_eq!(level.game, want);
    let placed = |class: &str| level.objects.iter().any(|o| o.actor.as_ref().is_some_and(|a| a.class == class));
    assert!(!placed("Hands") && !placed("PlayerCharacter"), "none placed");
    let player = level.objects.iter().find(|o| matches!(o.kind, ObjectKind::Player)).expect("a Player").clone();
    assert!(player.actor.is_none(), "the Player has no class of its own");

    // Its Player on a floor, with the Apartment's Level Settings.
    let mut app = game_app(GamePlugin);
    app.world_mut().spawn(player_camera());
    app.init_resource::<nos_engine::bake::BakeCountdown>().init_resource::<CurrentLevel>();
    replace_level(app.world_mut(), &Level { objects: vec![floor(), player], ..level });
    run(&mut app, 0.3);
    let player = object_named(&mut app, "Player");
    assert_eq!(app.world().get::<ActorData>(player).map(|a| a.class.as_str()), Some("PlayerCharacter"));
    let hud = object_named(&mut app, "Hands");
    assert_eq!(app.world().get::<ActorData>(hud).map(|a| a.class.as_str()), Some("Hands"));
    assert_eq!(prompt(&mut app), "", "Hands made its widget: nothing to use here");
}

/// Held by the editor (its Pause) not even a class that ticks while the game is
/// paused does, and none is told; a step is one tick.
#[test]
fn cpp_classes_stand_still_while_the_editor_holds_the_game() {
    use nos_engine::pause::{set_held, step_frame};
    let mut app = test_app_with(60.0, GamePlugin);
    app.add_cpp_game(pause_probe_test_classes);
    let data = LevelObjectData::new("Probe", Transform::IDENTITY, ObjectKind::Empty).with_actor(actor("PauseProbe", &[]));
    let probe = spawn_object(app.world_mut(), &data);
    let tags = |app: &App| app.world().get::<nos_engine::level::Tags>(probe).map(|t| t.0.clone()).unwrap_or_default();
    for _ in 0..5 {
        app.update();
    }
    set_held(app.world_mut(), true);
    run(&mut app, 1.0);
    assert_eq!(tags(&app), ["StartsUnpaused"], "its 10th tick didn't come");
    // It comes a frame at a time, and pauses the game itself.
    let mut steps = 0;
    while tags(&app).len() == 1 && steps < 20 {
        step_frame(app.world_mut());
        app.update();
        app.update();
        steps += 1;
    }
    assert!((4..=6).contains(&steps), "one tick a step: {steps}");
    assert_eq!(tags(&app), ["StartsUnpaused", "Paused"]);
    run(&mut app, 1.0);
    assert_eq!(tags(&app).len(), 2, "its 30 ticks in the pause wait too");
    set_held(app.world_mut(), false);
    run(&mut app, 1.0);
    assert!(tags(&app).contains(&"GoesOn".to_string()));
}

#[test]
fn cpp_input_actions_follow_their_keys() {
    let mut app = test_app_with(60.0, GamePlugin);
    app.add_cpp_game(action_probe_test_classes);
    let probe = LevelObjectData::new("Probe", Transform::IDENTITY, ObjectKind::Empty).with_actor(actor("ActionProbe", &[]));
    let probe = spawn_object(app.world_mut(), &probe);
    let tags = |app: &App| {
        let mut tags = app.world().get::<nos_engine::level::Tags>(probe).map(|t| t.0.clone()).unwrap_or_default();
        tags.sort();
        tags
    };
    run(&mut app, 0.1);
    assert_eq!(tags(&app), ["HasWalk", "RefusesUnknownKeys", "UseOnF"]);
    key(&mut app, KeyCode::KeyD, ButtonState::Pressed);
    run(&mut app, 0.05);
    key(&mut app, KeyCode::KeyD, ButtonState::Released);
    tap(&mut app, KeyCode::KeyF);
    // The car's context took F, held still: Use went up, Exit waits for F again.
    assert_eq!(tags(&app), ["HasWalk", "MoveRight", "RefusesUnknownKeys", "UseCompleted", "UseOnF", "UseStarted", "WalkOff"]);
    tap(&mut app, KeyCode::KeyF);
    assert!(tags(&app).contains(&"ExitStarted".to_string()), "F pressed again gets out");
    // Its context off, A does nothing.
    key(&mut app, KeyCode::KeyA, ButtonState::Pressed);
    run(&mut app, 0.1);
    assert!(!tags(&app).contains(&"MoveLeft".to_string()));
}

#[test]
fn cpp_characters_jump_turn_and_move_the_view_back() {
    let mut app = test_app_with(60.0, GamePlugin);
    app.add_cpp_game(jumper_test_classes);
    app.world_mut().spawn(player_camera());
    let player = LevelObjectData::new("Player", Transform::from_xyz(0.0, 0.0, 4.0), ObjectKind::Player);
    let jumper = |name: &str, x: f32, cancel: &str| {
        LevelObjectData::new(name, Transform::from_xyz(x, 0.0, 0.0), ObjectKind::Mannequin)
            .with_actor(actor("Jumper", &[("cancel", cancel)]))
    };
    for object in [floor(), player, jumper("Up", -2.0, "false"), jumper("Down", 2.0, "true")] {
        spawn_object(app.world_mut(), &object);
    }
    let mut highest = [0.0f32; 2];
    for _ in 0..60 {
        app.update();
        highest[0] = highest[0].max(position(&mut app, "Up").y);
        highest[1] = highest[1].max(position(&mut app, "Down").y);
    }
    assert!((highest[0] - 1.2).abs() < 0.15, "jumped its jump height: {}", highest[0]);
    assert!(highest[1] < 0.05, "stop_jumping took it back: {}", highest[1]);
    let mut query = app.world_mut().query::<(&Name, &nos_engine::level::Tags)>();
    let up = query.iter(app.world()).find(|(n, _)| n.as_str() == "Up").unwrap().1 .0.clone();
    assert_eq!(up, ["Orients", "FacesLook", "LooksAhead", "Arm", "PitchLimits"]);
    let mut query = app.world_mut().query::<&PlayerController>();
    assert_eq!(query.single(app.world()).unwrap().arm_length, 2.5);
}

/// The Apartment's PlayerCharacter: W, S, A, D walk where the view faces, Shift
/// runs, Space jumps and V switches between first and third person.
#[test]
fn the_player_walks_runs_jumps_and_switches_view_with_its_actions() {
    let mut app = app(&[floor(), player(Vec3::ZERO)]);
    let player = {
        let mut query = app.world_mut().query_filtered::<Entity, With<PlayerController>>();
        query.single(app.world()).unwrap()
    };
    let at = |app: &mut App| position(app, "Player");

    walk(&mut app, 1.0);
    let walked = at(&mut app);
    assert!((walked.z + 4.0).abs() < 0.25 && walked.x.abs() < 0.01, "walked ahead at 4 m/s: {walked}");
    key(&mut app, KeyCode::ShiftLeft, ButtonState::Pressed);
    walk(&mut app, 0.5);
    key(&mut app, KeyCode::ShiftLeft, ButtonState::Released);
    run(&mut app, 0.05);
    let ran = at(&mut app);
    assert!((ran.z - walked.z + 4.0).abs() < 0.3, "ran at 8 m/s: {walked} -> {ran}");
    walk(&mut app, 0.5);
    assert!((at(&mut app).z - ran.z + 2.0).abs() < 0.25, "walks again once Shift is up");

    // A and D across; S back; all where the view faces: a quarter turn left
    // makes ahead -X.
    let before = at(&mut app);
    key(&mut app, KeyCode::KeyD, ButtonState::Pressed);
    run(&mut app, 0.5);
    key(&mut app, KeyCode::KeyD, ButtonState::Released);
    run(&mut app, 0.05);
    assert!(at(&mut app).x - before.x > 1.5, "D goes right");
    app.world_mut().get_mut::<Pawn>(player).unwrap().yaw = std::f32::consts::FRAC_PI_2;
    let before = at(&mut app);
    walk(&mut app, 0.5);
    let after = at(&mut app);
    assert!(before.x - after.x > 1.5 && (after.z - before.z).abs() < 0.05, "W goes where it looks: {before} -> {after}");
    key(&mut app, KeyCode::KeyS, ButtonState::Pressed);
    run(&mut app, 0.5);
    key(&mut app, KeyCode::KeyS, ButtonState::Released);
    run(&mut app, 0.05);
    assert!(at(&mut app).x - after.x > 1.5, "S comes back");
    let facing = *app.world().get::<Transform>(player).unwrap().forward();
    assert!(facing.abs_diff_eq(Vec3::NEG_X, 0.01), "first person faces where it looks, even walking back: {facing}");

    // Space jumps, once per press.
    key(&mut app, KeyCode::Space, ButtonState::Pressed);
    let mut highest = 0.0f32;
    for _ in 0..90 {
        app.update();
        highest = highest.max(at(&mut app).y);
    }
    assert!((highest - 1.2).abs() < 0.15, "jumped: {highest}");
    assert!(at(&mut app).y.abs() < 0.05, "landed and stays down while Space is held");
    key(&mut app, KeyCode::Space, ButtonState::Released);

    // V: third person, the view behind, turning to face where it walks.
    let controller = |app: &App| app.world().get::<PlayerController>(player).unwrap().arm_length;
    let orients = |app: &App| app.world().get::<Character>(player).unwrap().face_movement;
    assert_eq!((controller(&app), orients(&app)), (0.0, false), "first person as it starts");
    tap(&mut app, KeyCode::KeyV);
    assert_eq!((controller(&app), orients(&app)), (4.5, true), "third person");
    key(&mut app, KeyCode::KeyS, ButtonState::Pressed);
    run(&mut app, 1.0);
    key(&mut app, KeyCode::KeyS, ButtonState::Released);
    let facing = *app.world().get::<Transform>(player).unwrap().forward();
    assert!(facing.abs_diff_eq(Vec3::X, 0.05), "turned to walk back: {facing}");
    tap(&mut app, KeyCode::KeyV);
    assert_eq!((controller(&app), orients(&app)), (0.0, false), "first person again");
}

/// The Apartment's PlayerCharacter turns the view with its "Look", bound to the
/// mouse's movement: as much as the engine turned it before (0.0025 radians a
/// pixel, up and down to 1.45), and not while the cursor is the widgets'.
#[test]
fn the_player_looks_with_the_mouse_through_its_action() {
    use bevy::input::mouse::MouseMotion;
    use nos_engine::player::{set_input_mode, InputMode};
    let mut app = app(&[floor(), player(Vec3::ZERO)]);
    let player = {
        let mut query = app.world_mut().query_filtered::<Entity, With<PlayerController>>();
        query.single(app.world()).unwrap()
    };
    let look = |app: &App| {
        let pawn = app.world().get::<Pawn>(player).unwrap();
        (pawn.yaw, pawn.pitch)
    };
    let mouse = |app: &mut App, x: f32, y: f32| {
        app.world_mut().send_event(MouseMotion { delta: Vec2::new(x, y) });
        app.update();
    };
    let near = |a: (f32, f32), b: (f32, f32)| (a.0 - b.0).abs() < 1e-5 && (a.1 - b.1).abs() < 1e-5;
    let controller = app.world().get::<PlayerController>(player).unwrap();
    assert_eq!((controller.view_pitch_min, controller.view_pitch_max), (-1.45, 1.45), "its pitch limits");

    mouse(&mut app, 100.0, 0.0);
    assert!(near(look(&app), (-0.25, 0.0)), "the mouse right turns right: {:?}", look(&app));
    mouse(&mut app, 0.0, -100.0);
    assert!(near(look(&app), (-0.25, 0.25)), "the mouse away looks up: {:?}", look(&app));
    for _ in 0..10 {
        mouse(&mut app, 0.0, -150.0);
    }
    assert!(near(look(&app), (-0.25, 1.45)), "no further than its limit: {:?}", look(&app));
    let facing = *app.world().get::<Transform>(player).unwrap().forward();
    assert!(facing.abs_diff_eq(Vec3::new(0.25f32.sin(), 0.0, -0.25f32.cos()), 0.02), "the body turned too: {facing}");

    // The cursor out for widgets: the mouse works them, not the view.
    set_input_mode(app.world_mut(), InputMode::GameAndWidgets);
    app.update();
    mouse(&mut app, 100.0, 100.0);
    assert!(near(look(&app), (-0.25, 1.45)), "still: {:?}", look(&app));
    set_input_mode(app.world_mut(), InputMode::Game);
    app.update();
    mouse(&mut app, 0.0, 100.0);
    assert!(near(look(&app), (-0.25, 1.2)), "the game's again: {:?}", look(&app));

    // Inverted, the mouse away looks down.
    let fields = [("invert_look", "true"), ("look_sensitivity", "0.001")];
    let inverted = LevelObjectData::new("Player", Transform::IDENTITY, ObjectKind::Player).with_actor(actor("PlayerCharacter", &fields));
    let mut app = self::app(&[floor(), inverted]);
    let player = {
        let mut query = app.world_mut().query_filtered::<Entity, With<PlayerController>>();
        query.single(app.world()).unwrap()
    };
    app.world_mut().send_event(MouseMotion { delta: Vec2::new(0.0, -100.0) });
    app.update();
    let pitch = app.world().get::<Pawn>(player).unwrap().pitch;
    assert!((pitch + 0.1).abs() < 1e-5, "inverted: {pitch}");
}

/// The Flashlight class on an object of its own, as in the Apartment.
fn flashlight() -> LevelObjectData {
    LevelObjectData::new("Flashlight", Transform::IDENTITY, ObjectKind::Empty).with_actor(actor("Flashlight", &[]))
}

/// The Apartment's Flashlight: the beam the engine's own flashlight had (warm
/// white, 1.8 bright, 14 m, 24 degrees), off as play starts, F switching it,
/// held low and right of the eyes, keeping up with the view at once but turning
/// after it (14 a second), from the eyes in third person too; gone on Stop.
#[test]
fn the_flashlight_switches_with_f_and_follows_the_view() {
    use nos_engine::render::LightHidden;
    // A wall 1.5 m behind where the player will look, to pull the view in.
    let look = Quat::from_rotation_y(1.0);
    let wall = Transform::from_translation(look * Vec3::Z * 1.5 + Vec3::Y * 1.5).with_rotation(look);
    let mut app = app(&[floor(), player(Vec3::ZERO), flashlight(), solid(Shape::Cuboid { size: [4.0, 3.0, 0.2] }, wall)]);
    let player = {
        let mut query = app.world_mut().query_filtered::<Entity, With<PlayerController>>();
        query.single(app.world()).unwrap()
    };
    let beam = |app: &mut App| {
        let mut query = app.world_mut().query_filtered::<(Entity, &NosSpotLight, &GlobalTransform), With<LevelObject>>();
        query.iter(app.world()).map(|(e, l, t)| (e, l.clone(), t.compute_transform())).next()
    };
    let shining = |app: &mut App| {
        let (light, ..) = beam(app).unwrap();
        app.world().get::<LightHidden>(light).is_none()
    };
    let (_, light, _) = beam(&mut app).expect("its object is the light");
    let old = NosSpotLight::default();
    assert_eq!((light.color, light.intensity, light.range, light.angle), (old.color, old.intensity, old.range, old.angle));
    assert!(light.fades_evenly, "a wall right in front of it keeps its colour");
    assert!(light.fog_glow > 0.0 && light.fog_glow < 1.0, "not too bright in fog near the eye: {}", light.fog_glow);
    assert!(!shining(&mut app), "off as play starts");
    tap(&mut app, KeyCode::KeyF);
    assert!(shining(&mut app), "F switches it on");

    // Held low and right of the eyes, turning after the view.
    let eyes = Vec3::Y * app.world().get::<Character>(player).unwrap().eye_height;
    app.world_mut().get_mut::<Pawn>(player).unwrap().yaw = 1.0;
    run(&mut app, 0.05);
    let (.., held) = beam(&mut app).unwrap();
    assert!(held.translation.abs_diff_eq(eyes + look * Vec3::new(0.2, -0.25, 0.0), 1e-3), "{held:?}");
    let early = held.rotation.to_euler(EulerRot::YXZ).0;
    assert!(early > 0.1 && early < 0.95, "lags behind: {early}");
    run(&mut app, 1.0);
    let (.., held) = beam(&mut app).unwrap();
    assert!(held.rotation.angle_between(look) < 0.01, "caught up: {held:?}");

    // In third person the view is behind, pulled in by the wall; the beam
    // still at the eyes, from the frame V is pressed.
    key(&mut app, KeyCode::KeyV, ButtonState::Pressed);
    app.update();
    let (.., held) = beam(&mut app).unwrap();
    assert!(held.translation.abs_diff_eq(eyes + look * Vec3::new(0.2, -0.25, 0.0), 1e-3), "third person: {held:?}");
    key(&mut app, KeyCode::KeyV, ButtonState::Released);
    run(&mut app, 0.1);
    let view = {
        let mut query = app.world_mut().query_filtered::<&GlobalTransform, With<PlayerCamera>>();
        query.single(app.world()).unwrap().translation()
    };
    let back = view.distance(eyes);
    assert!(back > 0.3 && back < 1.5, "the view pulled in: {back}");
    let (.., held) = beam(&mut app).unwrap();
    assert!(held.translation.abs_diff_eq(eyes + look * Vec3::new(0.2, -0.25, 0.0), 1e-3), "still at the eyes: {held:?}");

    tap(&mut app, KeyCode::KeyF);
    assert!(!shining(&mut app), "and off again");
    tap(&mut app, KeyCode::KeyF);
    stop(&mut app);
    assert!(beam(&mut app).is_none(), "no light after Stop");
}

/// The Apartment's Flashlight flickers as it's switched on, as its Switch On curve
/// (the level's, a number curve of constant, straight and smooth keys) says: dark at
/// once, a flash, nearly dark, then on, dipping and coming up smoothly to its whole
/// intensity, where it stays; again from the start each time it's switched on.
#[test]
fn the_flashlight_flickers_on_by_its_curve() {
    let level = Level::load(&level_path("Apartment")).unwrap();
    let placed = level.objects.iter().find(|o| o.name == "Flashlight").and_then(|o| o.actor.clone()).expect("the Flashlight");
    let path = placed.fields["switch_on"].clone().into_rust::<String>().unwrap();
    assert_eq!(path, "Data/Flashlight Switch On.curve.ron");
    let curve = nos_engine::curve::Curve::load(&asset_root().join(&path)).unwrap();
    assert_eq!(curve.kind, nos_engine::curve::CurveKind::Number);
    let text = std::fs::read_to_string(asset_root().join(&path)).unwrap();
    assert_eq!(curve.to_text().unwrap(), text, "written as saving it writes it");
    let classes = game_app(GamePlugin);
    let flashlight = &classes.world().resource::<ActorRegistry>().0["Flashlight"];
    assert_eq!(flashlight.info("switch_on").asset, Some(AssetKind::Curve), "Properties offers curves");

    let light = LevelObjectData::new("Flashlight", Transform::IDENTITY, ObjectKind::Empty).with_actor(placed);
    let mut app = app(&[floor(), player(Vec3::ZERO), light]);
    let intensity = |app: &mut App| {
        let mut query = app.world_mut().query_filtered::<&NosSpotLight, With<LevelObject>>();
        query.single(app.world()).unwrap().intensity
    };
    let frames = |app: &mut App, n: usize| (0..n).for_each(|_| app.update());
    for again in [false, true] {
        key(&mut app, KeyCode::KeyF, ButtonState::Pressed);
        app.update();
        assert_eq!(intensity(&mut app), 0.0, "dark as it's switched on (again: {again})");
        key(&mut app, KeyCode::KeyF, ButtonState::Released);
        frames(&mut app, 4); // 4/60 s
        assert!((intensity(&mut app) - 1.8 * 0.8).abs() < 1e-4, "a flash: {}", intensity(&mut app));
        frames(&mut app, 4); // 8/60
        assert!((intensity(&mut app) - 1.8 * 0.1).abs() < 1e-4, "nearly dark: {}", intensity(&mut app));
        frames(&mut app, 5); // 13/60
        assert!((intensity(&mut app) - 1.8).abs() < 1e-4, "on: {}", intensity(&mut app));
        frames(&mut app, 7); // 20/60: between the dip and the top, as the curve says
        let expected = 1.8 * curve.values_at(20.0 / 60.0)[0];
        assert!(expected < 1.2 && (intensity(&mut app) - expected).abs() < 1e-3, "{} {expected}", intensity(&mut app));
        run(&mut app, 1.0);
        assert!((intensity(&mut app) - 1.8).abs() < 1e-5, "and then steady: {}", intensity(&mut app));
        tap(&mut app, KeyCode::KeyF);
    }
}

/// Curves read from C++ (CurveProbe.cpp): a number curve given in a field of
/// AssetKind::Curve, a colour and a vector curve by name and by path, the time range;
/// none for one of another kind, or one that isn't there.
#[test]
fn cpp_reads_curves_of_each_kind() {
    let folder = std::env::temp_dir().join(format!("nos_curve_probe_{}", std::process::id()));
    let write = |path: &str, text: &str| {
        let file = folder.join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    };
    write("Data/Fade.curve.ron", "(kind: Number, channels: [(keys: [(time: 0.0, value: 1.0, interpolation: Linear), (time: 2.0, value: 0.0)])])");
    write("Tint.curve.ron", "(kind: Colour, channels: [(keys: [(time: 0.0, value: 0.0, interpolation: Linear), (time: 4.0, value: 1.0)], after: PingPong)])");
    write("Data/Path.curve.ron", "(kind: Vector, channels: [(), (), (keys: [(time: 0.0, value: 3.0, interpolation: Linear), (time: 0.5, value: 4.0)], after: Extend)])");
    let mut app = test_app_with(60.0, GamePlugin);
    app.add_cpp_game(curve_probe_test_classes);
    app.world_mut().resource_mut::<nos_engine::actor::DataAssets>().read_from(&folder);
    assert_eq!(app.world().resource::<ActorRegistry>().0["CurveProbe"].info("curve").asset, Some(AssetKind::Curve));
    let probe = LevelObjectData::new("Probe", Transform::IDENTITY, ObjectKind::Empty).with_actor(actor("CurveProbe", &[("curve", r#""Data/Fade.curve.ron""#)]));
    let probe = spawn_object(app.world_mut(), &probe);
    run(&mut app, 0.1);
    let mut tags = app.world().get::<nos_engine::level::Tags>(probe).map(|t| t.0.clone()).unwrap_or_default();
    tags.sort();
    assert_eq!(tags, ["Alpha=1.00", "From=0.00", "None of another kind", "Red=0.50", "To=2.00", "Value=0.75", "Z=5.00"]);
    let _ = std::fs::remove_dir_all(&folder);
}

/// Perception from C++ (PerceptionProbe.cpp): its sight as placed in Properties >
/// Perception, set and read back, hearing turned on from code, light.brightness_at,
/// and on_perception_changed as the player comes into view, leaves it, and a noise
/// made for them is heard.
#[test]
fn cpp_perception_sees_hears_and_is_set_and_read_back() {
    use nos_engine::actor::{Perception, SightSense};
    let mut app = test_app_with(60.0, GamePlugin);
    app.add_cpp_game(perception_probe_test_classes);
    spawn_object(app.world_mut(), &floor());
    spawn_object(app.world_mut(), &lamp("Bulb"));
    let pawn = spawn_object(app.world_mut(), &player(Vec3::new(0.0, 0.0, 5.0)));
    // (The lamp shown once the frame has worked out what's shown.)
    run(&mut app, 0.1);
    let mut probe = LevelObjectData::new("Probe", Transform::from_xyz(0.0, 1.0, 0.0), ObjectKind::Empty)
        .with_actor(actor("PerceptionProbe", &[("lamp", "\"Bulb\"")]));
    probe.perception = Perception { sight: Some(SightSense { angle: 45.0, ..Default::default() }), hearing: None };
    let probe = spawn_object(app.world_mut(), &probe);
    run(&mut app, 0.1);
    let tags = |app: &App| app.world().get::<nos_engine::level::Tags>(probe).map(|t| t.0.clone()).unwrap_or_default();
    assert_eq!(tags(&app), ["Begun", "Lit"], "the player behind it");
    let put = |app: &mut App, at: Vec3| {
        app.world_mut().get_mut::<Transform>(pawn).unwrap().translation = at;
        run(app, 0.1);
    };
    put(&mut app, Vec3::new(0.0, 0.0, -5.0));
    assert_eq!(tags(&app), ["Begun", "Lit", "Saw"]);
    put(&mut app, Vec3::new(0.0, 0.0, 5.0));
    // As it lost the player it made a noise for them there, and heard it.
    assert_eq!(tags(&app), ["Begun", "Lit", "Saw", "Lost", "Heard"]);
}

#[test]
fn cpp_lights_are_added_set_and_read_back() {
    let mut app = test_app_with(60.0, GamePlugin);
    app.add_cpp_game(light_probe_test_classes);
    let fields = [("other", "\"Box\""), ("lamp", "\"Bar\""), ("baked", "\"Neon\""), ("sun", "\"Sun\"")];
    let probe = LevelObjectData::new("Probe", Transform::IDENTITY, ObjectKind::Empty).with_actor(actor("LightProbe", &fields));
    let probe = spawn_object(app.world_mut(), &probe);
    let mut thing = solid(Shape::Cuboid { size: [0.2; 3] }, Transform::IDENTITY);
    thing.name = "Box".into();
    spawn_object(app.world_mut(), &thing);
    let bar = ObjectKind::PointLight {
        color: [1.0; 3],
        intensity: 1.0,
        range: 4.0,
        mode: nos_engine::render::LightMobility::Dynamic,
        length: 0.0,
        shadows: true,
        fog_glow: 1.0,
        fades_evenly: false,
        fade_curve: nos_engine::render::FADE_CURVE,
        shine: 1.0,
        bounce: 1.0,
        bulb_size: 0.0,
        shadow_offset: nos_engine::render::SHADOW_OFFSET,
        shadow_offset_on_slopes: nos_engine::render::SHADOW_OFFSET_ON_SLOPES,
        shadows_in_fog: true,
        warmth: nos_engine::render::WHITE_WARMTH,
        colour_from_warmth: false,
        groups: Default::default(),
    };
    let neon = match bar.clone() {
        ObjectKind::PointLight { mode: _, color, intensity, range, length, shadows, fog_glow, fades_evenly, fade_curve, shine, bounce, bulb_size, shadow_offset, shadow_offset_on_slopes, shadows_in_fog, warmth, colour_from_warmth, groups } => {
            let mode = nos_engine::render::LightMobility::Baked;
            ObjectKind::PointLight { mode, color, intensity, range, length, shadows, fog_glow, fades_evenly, fade_curve, shine, bounce, bulb_size, shadow_offset, shadow_offset_on_slopes, shadows_in_fog, warmth, colour_from_warmth, groups }
        }
        _ => unreachable!(),
    };
    let neon = spawn_object(app.world_mut(), &LevelObjectData::new("Neon", Transform::IDENTITY, neon));
    let bar = spawn_object(app.world_mut(), &LevelObjectData::new("Bar", Transform::IDENTITY, bar));
    // A Baked sun, no Sky's time of day moving it.
    let sun = nos_engine::render::world_light::NosDirectionalLight { mobility: nos_engine::render::LightMobility::Baked, ..Default::default() };
    let sun = spawn_object(app.world_mut(), &LevelObjectData::new("Sun", Transform::IDENTITY, ObjectKind::DirectionalLight(sun)));
    run(&mut app, 0.1);
    let tags = app.world().get::<nos_engine::level::Tags>(probe).map(|t| t.0.clone()).unwrap_or_default();
    assert_eq!(tags, ["Added", "OneLight", "Settings", "Hidden", "NotALight", "Warmth", "Tube", "Looks", "Shadows", "Groups", "Baked", "BakedSun"]);
    let ObjectKind::DirectionalLight(placed) = &app.world().get::<nos_engine::level::LevelObject>(sun).unwrap().0 else { unreachable!() };
    assert_eq!(placed.intensity, 0.9, "a Baked sun, as placed");
    assert_eq!(app.world().get::<NosPointLight>(neon).unwrap().intensity, 1.0, "a Baked light, as placed");
    assert_eq!(app.world().get::<NosPointLight>(bar).unwrap().length, 1.25, "the bar's tube, from C++");
    assert_eq!(app.world().get::<NosPointLight>(bar).unwrap().bulb_size, 0.5, "and how thick it is");
    assert_eq!(app.world().get::<NosPointLight>(bar).unwrap().groups, nos_engine::render::LightGroups::new(false, false, true), "and what it lights");
}

/// The particles group from C++ (tests/cpp/ParticleProbe.cpp): the Apartment's tube
/// sparks played at a place and attached, nothing for a file that isn't there or no
/// object, a Particles object of the level turned off and on.
#[test]
fn cpp_plays_particle_systems_and_turns_particles_off_and_on() {
    use nos_engine::particles::{particle_places, particles_out, Particles, ParticlesPlugin, SpawnedParticles};
    let mut app = test_app_with(60.0, (GamePlugin, ParticlesPlugin));
    app.add_cpp_game(particle_probe_test_classes);
    let dust = spawn_object(app.world_mut(), &LevelObjectData::new("Dust", Transform::IDENTITY, ObjectKind::Particles(Particles::dust())));
    let fields = [("system", "\"Particles/Tube Sparks.particles.ron\""), ("target", "\"Dust\"")];
    let probe = LevelObjectData::new("Probe", Transform::from_xyz(-4.0, 0.0, 0.0), ObjectKind::Empty).with_actor(actor("ParticleProbe", &fields));
    let probe = spawn_object(app.world_mut(), &probe);
    app.update();
    let tags = app.world().get::<nos_engine::level::Tags>(probe).map(|t| t.0.clone()).unwrap_or_default();
    assert_eq!(tags, ["Spawned", "Attached", "Refused", "Off", "On", "NotParticles", "Waiting", "Kept"]);
    run(&mut app, 0.1);
    let mut played: Vec<(Entity, Option<Entity>, bool)> = app
        .world_mut()
        .query::<(Entity, &SpawnedParticles, Option<&ChildOf>)>()
        .iter(app.world())
        .map(|(e, p, on)| (e, on.map(ChildOf::parent), p.auto_destroy))
        .collect();
    // Tube Sparks: 40 sparks times its Amount, and 10 of smoke; the waiting one at half;
    // the one kept without Auto Destroy attached.
    use nos_engine::particles::ParameterValue::Number;
    let amount = |app: &App, e: Entity| nos_engine::particles::parameter_value(app.world(), e, "Amount");
    played.sort_by_key(|(e, on, destroys)| (on.is_some(), !destroys, amount(&app, *e) != Some(Number(1.0))));
    assert_eq!(played.len(), 4, "{played:?}");
    assert!(played[2..].iter().all(|(_, on, _)| *on == Some(probe)), "two attached to the probe: {played:?}");
    assert!(!played[3].2 && played[..3].iter().all(|(_, _, destroys)| *destroys), "one without Auto Destroy: {played:?}");
    let near = |e: Entity, to: Vec3| particle_places(app.world(), e).iter().any(|at| at.distance(to) < 0.8);
    assert_eq!((amount(&app, played[0].0), amount(&app, played[1].0)), (Some(Number(1.0)), Some(Number(0.5))), "set on the waiting one");
    assert!(particles_out(app.world(), played[0].0) >= 45, "its sparks' burst and smoke");
    let halved = particles_out(app.world(), played[1].0);
    assert!((25..=31).contains(&halved), "half its sparks, once activated: {halved}");
    assert!(near(played[0].0, Vec3::new(1.0, 2.0, 3.0)) && near(played[2].0, Vec3::new(-4.0, 0.5, 0.0)));
    assert!(particles_out(app.world(), dust) > 0, "the dust on again");
}

#[test]
fn cpp_spawns_objects_and_plays_sounds_with_settings() {
    use nos_engine::sound::{Attenuation, FalloffCurve, SoundPlace, SoundShape, SoundSource, Voice};
    let mut app = test_app_with(60.0, GamePlugin);
    app.add_cpp_game(spawn_probe_test_classes);
    // The prefab as Details sets it: a path in the Apartment's assets/.
    let fields = [("prefab", "\"Lights/Standby Lamp.prefab.ron\"")];
    let probe = LevelObjectData::new("Probe", Transform::IDENTITY, ObjectKind::Empty).with_actor(actor("SpawnProbe", &fields));
    let probe = spawn_object(app.world_mut(), &probe);
    app.update();
    let tags = |app: &App, e: Entity| app.world().get::<nos_engine::level::Tags>(e).map(|t| t.0.clone()).unwrap_or_default();
    assert_eq!(tags(&app, probe), ["Spawned", "Refused", "Plain", "NoPrefab", "Played", "Silent"]);

    // The prefab's two objects, its middle at (4, 0, -2) turned a quarter left.
    let from_prefab: Vec<(Entity, String, Vec3)> = app
        .world_mut()
        .query::<(Entity, &Name, &nos_engine::level::Tags, &Transform)>()
        .iter(app.world())
        .filter(|(_, _, tags, _)| tags.0.iter().any(|t| t == "FromPrefab"))
        .map(|(e, name, _, at)| (e, name.to_string(), at.translation))
        .collect();
    assert_eq!(from_prefab.len(), 2, "{from_prefab:?}");
    let place = |name: &str| from_prefab.iter().find(|(_, n, _)| n == name).unwrap_or_else(|| panic!("{name}: {from_prefab:?}")).2;
    assert!(place("Standby Lamp").abs_diff_eq(Vec3::new(4.0, 2.2, -2.0), 1e-4), "{}", place("Standby Lamp"));
    assert!(place("Standby Light").abs_diff_eq(Vec3::new(4.0, 2.2, -1.81), 1e-4), "turned with it: {}", place("Standby Light"));

    // The voices, with the settings as given in C++.
    let mut voices: Vec<(SoundSource, SoundPlace)> =
        app.world_mut().query::<&Voice>().iter(app.world()).map(|v| (v.source().clone(), v.place())).collect();
    voices.sort_by(|a, b| a.0.sound.cmp(&b.0.sound));
    let custom = SoundSource {
        sound: "Sounds/Doors/door_unlock.wav".into(),
        volume: 0.5,
        pitch: 1.5,
        vary_volume: 0.2,
        vary_pitch: 0.1,
        looping: true,
        pause: [1.0, 2.0],
        fade: 0.25,
        group: "Music".into(),
        attenuation: Some(Attenuation {
            shape: SoundShape::Box { size: [2.0, 3.0, 4.0] },
            falloff: 5.0,
            curve: FalloffCurve::Steep,
            through_walls: 0.1,
        }),
        ..default()
    };
    let ambient = SoundSource { attenuation: None, ..SoundSource::ambient("Sounds/Ambience/rain_on_window.wav") };
    assert_eq!(
        voices,
        [
            (ambient, SoundPlace::On(probe)),
            (SoundSource::once("Sounds/Doors/door_locked.wav"), SoundPlace::Everywhere),
            (custom, SoundPlace::At(Vec3::new(1.0, 2.0, 3.0))),
        ]
    );

    // The object made, its class begun the next frame with its fields; gone on Stop.
    run(&mut app, 0.1);
    let made = app.world_mut().query::<(Entity, &Name)>().iter(app.world()).find(|(_, n)| n.as_str() == "Made").unwrap().0;
    assert_eq!(tags(&app, made), ["Spawned", "Child", "made"]);
    assert_eq!(app.world().get::<Transform>(made).unwrap().translation, Vec3::new(1.0, 2.0, 3.0));
    stop(&mut app);
    assert!(app.world().get_entity(made).is_err(), "what play made goes with Stop");
    assert!(from_prefab.iter().all(|(e, ..)| app.world().get_entity(*e).is_err()), "the prefab's objects too");
}

#[test]
fn cpp_screen_effect_vectors_are_set_and_read_back() {
    use nos_engine::cctv::{CctvPlugin, SecurityCamera};
    let mut app = test_app_with(60.0, (GamePlugin, CctvPlugin));
    app.add_cpp_game(effect_probe_test_classes);
    let fields = [("shader", "\"Shaders/Vignette.wgsl\"")];
    let camera = LevelObjectData::new("Cam", Transform::IDENTITY, ObjectKind::Camera(SecurityCamera::default()))
        .with_actor(actor("EffectProbe", &fields));
    let camera = spawn_object(app.world_mut(), &camera);
    run(&mut app, 0.1);
    let tags = app.world().get::<nos_engine::level::Tags>(camera).map(|t| t.0.clone()).unwrap_or_default();
    assert_eq!(tags, ["Set", "ReadBack", "Unset", "NotOn", "Picture"]);
    let own = app.world().get::<nos_engine::render::picture::CameraPicture>(camera).expect("set from C++").0;
    assert_eq!((own.exposure, own.bloom), (Some(-1.0), None));
    assert_eq!((own.ambient_occlusion, own.occlusion_radius), (Some(2.0), Some(0.75)));
    let fog = (own.volumetric_fog, own.fog_brightness, own.fog_scattering, own.fog_distance, own.fog_baked_light);
    assert_eq!(fog, (Some(0.05), Some(0.5), Some(-0.25), Some(30.0), Some(2.0)));
    let effects = app.world().get::<ScreenEffects>(camera).expect("put on from C++");
    let vignette = effects.get("Shaders/Vignette.wgsl").unwrap();
    assert_eq!(vignette.vector("edge_colour"), Some([0.1, 0.2, 0.9, 0.0]));
}

#[test]
fn cpp_array_fields_are_shown_saved_and_given_to_the_class() {
    use nos_engine::actor::FieldKind;
    // A value as the level file writes it.
    let value = |text: &str| {
        let mut data = ActorData::new("");
        data.set("v", text).unwrap();
        data.fields.remove("v").unwrap()
    };
    let mut app = test_app_with(60.0, GamePlugin);
    app.add_cpp_game(array_probe_test_classes);
    // The editor knows each array's elements, also where the default is empty.
    let class = &app.world().resource::<ActorRegistry>().0["ArrayProbe"];
    let kinds: Vec<_> = class.arrays.iter().map(|(name, kind)| (name.as_str(), *kind)).collect();
    let expected = [("codes", FieldKind::Int), ("delays", FieldKind::Float), ("names", FieldKind::Text), ("switches", FieldKind::Bool)];
    assert_eq!(kinds, expected);
    let defaults: Vec<_> = class.defaults.iter().map(|(name, value)| (name.as_str(), value.clone())).collect();
    assert_eq!(defaults[0], ("codes", value("[]")));
    assert_eq!(defaults[1], ("delays", value("[0.1, 2.5]")), "as Rust saves f32s");
    assert_eq!(defaults[3], ("switches", value("[true]")));

    // As the level gives them: the class gets each element, in order.
    let tags_of = |app: &App, e: Entity| app.world().get::<nos_engine::level::Tags>(e).map(|t| t.0.clone()).unwrap_or_default();
    let fields = [("delays", "[1, 0.5, 0.25]"), ("codes", "[7, 3]"), ("switches", "[false, true]"), ("names", r#"["Hall", ""]"#)];
    let given = LevelObjectData::new("Given", Transform::IDENTITY, ObjectKind::Empty).with_actor(actor("ArrayProbe", &fields));
    let plain = LevelObjectData::new("Plain", Transform::IDENTITY, ObjectKind::Empty).with_actor(actor("ArrayProbe", &[]));
    let (given, plain) = (spawn_object(app.world_mut(), &given), spawn_object(app.world_mut(), &plain));
    run(&mut app, 0.1);
    assert_eq!(tags_of(&app, given), ["Delays.3.18", "Code.7", "Code.3", "Off", "On", "Name=Hall", "Name="]);
    assert_eq!(tags_of(&app, plain), ["Delays.2.26", "On"], "its defaults");
}

#[test]
fn cpp_object_fields_are_shown_and_given_the_objects_they_name() {
    use nos_engine::actor::FieldKind;
    let mut app = test_app_with(60.0, GamePlugin);
    app.add_cpp_game(object_probe_test_classes);
    // The editor knows which fields name an object, and of which class.
    let registry = app.world().resource::<ActorRegistry>();
    let class = &registry.0["ObjectProbe"];
    let objects: Vec<_> = class.objects.iter().map(|(n, c)| (n.as_str(), c.as_str())).collect();
    assert_eq!(objects, [("door", "Door"), ("others", ""), ("target", "")]);
    assert_eq!(class.arrays.get("others"), Some(&FieldKind::Object));
    // A value as the level file writes it.
    let value = |text: &str| {
        let mut data = ActorData::new("");
        data.set("v", text).unwrap();
        data.fields.remove("v").unwrap()
    };
    let defaults: Vec<_> = class.defaults.iter().map(|(n, v)| (n.as_str(), v.clone())).collect();
    assert_eq!(defaults[0], ("door", value(r#""""#)), "none by default");
    assert_eq!(defaults[1], ("others", value("[]")));
    // The Apartment's classes that name an object.
    assert_eq!(registry.0["Keypad"].objects.get("door").map(String::as_str), Some("Door"));
    assert!(registry.0["EventZone"].calls.contains("tell"), "an EventZone tells objects events");

    // As the level gives them, by name: the class gets the objects.
    let tags_of = |app: &App, e: Entity| app.world().get::<nos_engine::level::Tags>(e).map(|t| t.0.clone()).unwrap_or_default();
    let fields = [("target", r#""Lamp""#), ("door", r#""Door""#), ("others", r#"["Probe", "", "Gone", "Lamp"]"#)];
    let given = LevelObjectData::new("Probe", Transform::IDENTITY, ObjectKind::Empty).with_actor(actor("ObjectProbe", &fields));
    // A door field given something that isn't a Door: none.
    let wrong = LevelObjectData::new("Wrong", Transform::IDENTITY, ObjectKind::Empty).with_actor(actor("ObjectProbe", &[("door", r#""Lamp""#)]));
    let plain = LevelObjectData::new("Plain", Transform::IDENTITY, ObjectKind::Empty).with_actor(actor("ObjectProbe", &[]));
    let lamp = LevelObjectData::new("Lamp", Transform::IDENTITY, ObjectKind::Empty);
    let [given, wrong, plain] = [given, wrong, plain].map(|o| spawn_object(app.world_mut(), &o));
    spawn_object(app.world_mut(), &lamp);
    spawn_object(app.world_mut(), &door(&[]));
    run(&mut app, 0.1);
    assert_eq!(tags_of(&app, given), ["Target=Lamp", "Door=Door", "Other0=Probe", "Other1=none", "Other2=none", "Other3=Lamp"]);
    assert_eq!(tags_of(&app, wrong), ["Target=none", "Door=none"]);
    assert_eq!(tags_of(&app, plain), ["Target=none", "Door=none"], "its defaults");
}

#[test]
fn cpp_data_assets_are_read_by_field_name_and_kind() {
    use nos_engine::actor::{
        cpp::{NosClass, NosValue},
        DataAssets, DataRegistry, FieldKind,
    };
    use std::mem::{offset_of, size_of};
    let mut layout = [0u32; 16];
    // SAFETY: it writes fewer than 16 numbers.
    let count = unsafe { data_probe_layout(layout.as_mut_ptr()) } as usize;
    let rust = [
        size_of::<NosValue>(),
        offset_of!(NosValue, count),
        offset_of!(NosValue, entity),
        offset_of!(NosValue, data),
        size_of::<NosClass>(),
        offset_of!(NosClass, ticks_when_paused),
        offset_of!(NosClass, data),
        offset_of!(NosClass, base),
        offset_of!(NosClass, on_hit),
    ];
    assert_eq!(&layout[..count], rust.map(|n| n as u32).as_slice());

    // A folder and a file name longer than the text C++ first asks with.
    let folder = std::env::temp_dir().join(format!("nos_data_probe_{}", std::process::id()));
    let long = format!("Keys/{}/{}.data.ron", "a".repeat(90), "b".repeat(60));
    let write = |path: &str, text: &str| {
        let file = folder.join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    };
    write("Keys/Master.data.ron", r#"(kind: "Key", fields: {"title": "Master", "ring": ["Keys/Hall.data.ron", "", "Hall.data.ron"]})"#);
    let hall = r#"(kind: "Key", fields: {"title": "Hall", "weight": 0.25, "teeth": 7, "brass": true, "notes": ["a", "b"], "cuts": [], "opens": "Hall.data.ron", "gone": 1})"#;
    write("Keys/Hall.data.ron", hall);
    write("Hall.data.ron", r#"(kind: "Lock", fields: {"room": "The Hall", "key": "Keys/Hall.data.ron"})"#);
    write(&long, r#"(kind: "Key")"#);
    let ring = r#"(kind: "Key", rows: [(name: "Brass", fields: {"title": "Brass", "teeth": 9, "opens": "Hall.data.ron", "next": {"table": "Ring", "row": "plain key"}}), (name: "Plain Key")])"#;
    write("Keys/Ring.table.ron", ring);

    let mut app = test_app_with(60.0, GamePlugin);
    app.add_cpp_game(data_probe_test_classes);
    app.world_mut().resource_mut::<DataAssets>().read_from(&folder);
    let registry = app.world().resource::<ActorRegistry>();
    let class = &registry.0["DataProbe"];
    assert!(!registry.0.contains_key("Key"), "a kind of data isn't a class of objects");
    let takes: Vec<_> = class.data.iter().map(|(field, kind)| (field.as_str(), kind.as_str())).collect();
    assert_eq!(takes, [("item", "Key"), ("spares", "Key"), ("usual", "Key")]);
    assert_eq!(class.arrays["spares"], FieldKind::Data);
    assert_eq!(class.default_of("usual").cloned().map(|v| v.into_rust::<String>().unwrap()).as_deref(), Some("Keys/Master.data.ron"));
    let key = &app.world().resource::<DataRegistry>().0["Key"].fields;
    assert_eq!((key.data["opens"].as_str(), key.data["ring"].as_str()), ("Lock", "Key"));
    assert_eq!((key.info("weight").units, key.arrays["cuts"]), (Some(nos_engine::actor::Unit::Kilograms), FieldKind::Float));
    // Fields choosing a table's row (nos::RowRef), with the kind its rows must be ("" for any).
    let rows: Vec<_> = class.rows.iter().map(|(field, kind)| (field.as_str(), kind.as_str())).collect();
    assert_eq!(rows, [("any_pick", ""), ("pick", "Key"), ("picks", "Key"), ("wrong_pick", "Lock")]);
    assert_eq!((class.arrays["picks"], key.rows["next"].as_str()), (FieldKind::Row, "Key"));

    let tags_of = |app: &App, e: Entity| app.world().get::<nos_engine::level::Tags>(e).map(|t| t.0.clone()).unwrap_or_default();
    let spares = format!(r#"["Keys/Hall.data.ron", "Gone.data.ron", "Hall.data.ron", "{long}"]"#);
    let picks = r#"[{"table": "Ring", "row": "Plain Key"}, {"table": "Keys/Ring.table.ron", "row": "Gold"}, {"table": "", "row": ""}]"#;
    let fields = [
        ("item", r#""Keys/Hall.data.ron""#),
        ("spares", spares.as_str()),
        ("look_up", r#""Hall""#),
        ("table", r#""Ring""#),
        ("pick", r#"{"table": "Keys/Ring.table.ron", "row": "BRASS"}"#),
        ("picks", picks),
        ("wrong_pick", r#"{"table": "Ring", "row": "Brass"}"#),
        ("any_pick", r#"{"table": "Ring", "row": "Plain Key"}"#),
    ];
    let probe = LevelObjectData::new("Probe", Transform::IDENTITY, ObjectKind::Empty).with_actor(actor("DataProbe", &fields));
    let probe = spawn_object(app.world_mut(), &probe);
    // A value of the wrong kind (a field that was a number before): the default,
    // with its values.
    let wrong = actor("DataProbe", &[("usual", "3"), ("spares", r#"["Keys/Hall.data.ron", 3]"#)]);
    let wrong = LevelObjectData::new("Wrong", Transform::IDENTITY, ObjectKind::Empty).with_actor(wrong);
    let wrong = spawn_object(app.world_mut(), &wrong);
    run(&mut app, 0.1);
    assert_eq!(tags_of(&app, wrong)[..2], ["Item=none", "Usual=Master 50g 4 cuts1 +Hall +none +none"]);
    assert!(!tags_of(&app, wrong).iter().any(|tag| tag.starts_with("Spare")));
    let all = format!("All=Hall Master {}", "b".repeat(60));
    // What can't be read (a DataRef that's none, a kind that isn't listed) is said
    // in the log, and the class goes on: it read the same again ("Same", no new tags).
    let read = [
        "Item=Hall 25g 7 brass a b cuts0",
        "Usual=Master 50g 4 cuts1 +Hall +none +none",
        "Spare0=Hall 25g 7 brass a b cuts0",
        "Spare1=none",
        "Spare2=none",
        "Spare3=Key 50g 4 cuts1",
        all.as_str(),
        "Found=Keys/Hall.data.ron",
        "A lock too",
        "Opens=The Hall with Hall",
        // Rows of a table of them, by the table's name.
        "Rows=Brass;Plain Key;",
        "Row=Brass 9 opens The Hall",
        "No lock row",
        "No gold",
        "Has=10",
        // Rows chosen in fields: Plain Key's title is its kind's default.
        "Pick=Brass Key none unset no lock any Key next Key 4",
        "Same",
    ];
    assert_eq!(tags_of(&app, probe), read);

    // Changed while playing: the same object in memory has the new values, and
    // the defaults where the file says nothing any more.
    let now = r#"(kind: "Key", fields: {"title": "Front", "ring": ["Keys/Master.data.ron"]})"#;
    nos_engine::actor::read_data_again(app.world_mut(), "Keys/Hall.data.ron", now);
    // The table too, as the editor does while playing: its Brass row the same object in
    // memory with its new values, Plain Key taken out, Gold added.
    let ring = r#"(kind: "Key", rows: [(name: "brass", fields: {"title": "Brass", "teeth": 11}), (name: "Gold")])"#;
    nos_engine::actor::read_table_again(app.world_mut(), "Keys/Ring.table.ron", ring);
    run(&mut app, 0.4);
    let tags = tags_of(&app, probe);
    assert_eq!(tags[tags.len() - 2..], ["LaterRow=Brass 11 rows brass;Gold;", "Later=Front Front 50g 4 cuts1 +Master"]);
    stop(&mut app);
    let _ = std::fs::remove_dir_all(folder);
}

#[test]
fn the_apartment_starts_in_its_project_start_level() {
    let project = ProjectSettings::load(&project_file());
    assert_eq!(project.name(), "Apartment", "Project Settings > Description");
    // Whichever level the project's own file names (Project Settings > Levels > Start
    // Level) is the one that opens, and it's one of the game's levels.
    let named = project.levels.start_level.trim();
    assert!(!named.is_empty(), "project.ron names a start level");
    let start = nos_engine::level::level_to_start(&project, &["apartment".to_owned()]).expect("a start level");
    assert_eq!(start, asset_root().join(named), "Project Settings > Levels");
    assert!(Level::load(&start).is_ok(), "{} opens", start.display());
    assert_eq!(project.editor_start_level(), Some(start), "the editor opens the same one first");
    // A level on the command line comes first (`--level`): the Apartment, whatever the start level.
    let apartment = level_path("Apartment");
    let args = ["apartment".to_owned(), "--level".to_owned(), apartment.display().to_string()];
    assert_eq!(nos_engine::level::level_to_start(&project, &args), Some(apartment.clone()));
    assert!(Level::load(&apartment).is_ok(), "{} opens", apartment.display());
    // As the editor's Project Settings window saves it: the file is unchanged.
    let text = std::fs::read_to_string(project_file()).unwrap().replace("\r\n", "\n");
    assert_eq!(ProjectSettings::from_ron(&project.to_ron()).unwrap(), project, "saved, it reads back the same");
    // To the letter, but its collision section: until it's saved again the file
    // may keep its older trigger filters (read as collision filters).
    let saved = project.to_ron();
    if text.contains("trigger_filters:") {
        assert_eq!(without_collision(&text), without_collision(&saved));
    } else {
        assert_eq!(text, saved);
    }
}

/// A project file's text without its `collision: ( ... ),` section.
fn without_collision(text: &str) -> String {
    let start = text.find("\n    collision: (").expect("a collision section");
    let end = start + 1 + text[start + 1..].find("\n    ),").expect("its end") + "\n    ),".len();
    format!("{}{}", &text[..start], &text[end..])
}

#[test]
fn apartment_keypad_and_zones_name_objects_of_the_level() {
    let level = Level::load(&level_path("Apartment")).unwrap();
    let named = |class: &str, field: &str| -> Vec<String> {
        let of_class = level.objects.iter().filter_map(|o| o.actor.as_ref()).filter(|a| a.class == class);
        of_class.filter_map(|a| a.fields.get(field)).map(|v| v.clone().into_rust::<String>().unwrap()).collect()
    };
    let has = |name: &str, class: &str| {
        level.objects.iter().any(|o| o.name == name && o.actor.as_ref().is_some_and(|a| class.is_empty() || a.class == class))
    };
    let doors = named("Keypad", "door");
    assert_eq!(doors, ["Bedroom Door"]);
    assert!(doors.iter().all(|d| has(d, "Door")), "a Keypad's door is a Door");
    // Each object a zone tells is in the level, and answers its event (its class
    // says so, or it's the engine's own for what it is).
    let zones = level.objects.iter().filter_map(|o| o.actor.as_ref()).filter(|a| a.class == "EventZone");
    let calls: Vec<(String, String)> =
        zones.flat_map(|a| a.fields.get("tell").cloned()).flat_map(|tell| {
            let calls = serde_json::to_value(tell).unwrap();
            let text = |call: &serde_json::Value, key: &str| call[key].as_str().unwrap_or_default().to_owned();
            calls.as_array().unwrap().iter().map(|call| (text(call, "object"), text(call, "event"))).collect::<Vec<_>>()
        }).collect();
    assert_eq!(calls.len(), 12, "{calls:?}");
    // (The Stalker is an animated model.)
    let mut app = app(&[]);
    app.init_asset::<bevy::gltf::Gltf>();
    for told in level.objects.iter().filter(|o| calls.iter().any(|(name, _)| *name == o.name)) {
        spawn_object(app.world_mut(), told);
    }
    run(&mut app, 0.3);
    for (object, event) in &calls {
        assert!(level.objects.iter().any(|o| o.name == *object), "{object} is in the level");
        let found = object_named(&mut app, object);
        let answered: Vec<String> = nos_engine::actor::answered_by(app.world(), found).into_iter().map(|e| e.name).collect();
        assert!(answered.contains(event), "{object} answers {event}: {answered:?}");
    }
}

/// A sky at `hours`, a light 2 m south of a window, and the NightPassing that
/// moves both.
fn night(hours: Option<f32>, fields: &[(&str, &str)]) -> Vec<LevelObjectData> {
    use nos_engine::render::{sky::Sky, LightMobility};
    let spot = ObjectKind::SpotLight {
        color: [0.5, 0.65, 1.0],
        intensity: 2.0,
        range: 30.0,
        angle: 18.0,
        // Both: a Baked light can't be moved or changed while playing.
        mode: LightMobility::Both,
        shadows: true,
        fog_glow: 1.0,
        fades_evenly: false,
        fade_curve: nos_engine::render::FADE_CURVE,
        shine: 1.0,
        bounce: 1.0,
        bulb_size: 0.0,
        shadow_offset: nos_engine::render::SPOT_SHADOW_OFFSET,
        shadow_offset_on_slopes: nos_engine::render::SPOT_SHADOW_OFFSET_ON_SLOPES,
        shadows_in_fog: true,
        warmth: nos_engine::render::WHITE_WARMTH,
        colour_from_warmth: false,
        groups: Default::default(),
    };
    let mut all = vec![("light_source", "\"Moonlight\""), ("window", "\"Window\"")];
    all.extend(fields);
    vec![
        LevelObjectData::new("Sky", Transform::IDENTITY, ObjectKind::Sky(Sky { time: hours, ..Sky::night() })),
        LevelObjectData::new("Window", Transform::from_xyz(1.0, 1.5, 5.0), ObjectKind::Empty),
        LevelObjectData::new("Moonlight", Transform::from_xyz(1.0, 3.0, 7.0), spot),
        LevelObjectData::new("Night", Transform::IDENTITY, ObjectKind::Empty).with_actor(actor("NightPassing", &all)),
    ]
}

fn sky_time(app: &mut App) -> Option<f32> {
    let mut query = app.world_mut().query::<&LevelObject>();
    let sky = query.iter(app.world()).find_map(|o| match &o.0 {
        ObjectKind::Sky(sky) => Some(sky.time),
        _ => None,
    });
    sky.expect("a sky")
}

fn brightness_of(app: &mut App, name: &str) -> f32 {
    let mut query = app.world_mut().query::<(&Name, &NosPointLight)>();
    query.iter(app.world()).find(|(n, _)| n.as_str() == name).unwrap().1.intensity
}

#[test]
fn the_night_goes_by_and_the_windows_light_goes_round_with_it() {
    // An hour of the night in a second and a half of play, past midnight.
    let fields = [("minutes_per_minute", "2400.0"), ("until", "0.5"), ("turn_per_hour", "90.0"), ("light_at_end", "0.5")];
    let mut app = app(&night(Some(23.5), &fields));
    let early = sky_time(&mut app).unwrap();
    assert!(early > 23.6 && early < 23.9, "0.3 s is 0.2 hours: {early}");
    let light = position(&mut app, "Moonlight");
    assert!(light.x < 0.9 && light.z > 6.5, "on its way west: {light}");

    run(&mut app, 2.0);
    let late = sky_time(&mut app).unwrap();
    assert!((late - 0.5).abs() < 1e-3, "it stays there: {late}");
    // A quarter turn round the window, clockwise seen from above, still
    // shining at it.
    let light = transform_of(&mut app, "Moonlight");
    assert!(light.translation.distance(Vec3::new(-1.0, 3.0, 5.0)) < 0.01, "{}", light.translation);
    assert!(light.forward().distance(Vec3::X) < 0.01, "{:?}", light.forward());
    assert!((brightness_of(&mut app, "Moonlight") - 1.0).abs() < 1e-3);

    stop(&mut app);
    assert_eq!(sky_time(&mut app), Some(23.5), "put back");
    assert_eq!(position(&mut app, "Moonlight"), Vec3::new(1.0, 3.0, 7.0));
    assert_eq!(brightness_of(&mut app, "Moonlight"), 2.0);
}

#[test]
fn no_night_goes_by_without_a_time_of_day_or_at_no_speed() {
    let mut timeless = app(&night(None, &[]));
    run(&mut timeless, 0.5);
    assert_eq!(sky_time(&mut timeless), None);
    assert_eq!(position(&mut timeless, "Moonlight"), Vec3::new(1.0, 3.0, 7.0));

    // At no speed, or already at the hour it stops at.
    for field in [("minutes_per_minute", "0.0"), ("until", "3.0")] {
        let mut still = app(&night(Some(3.0), &[field]));
        run(&mut still, 0.5);
        assert_eq!(sky_time(&mut still), Some(3.0), "{field:?}");
        assert_eq!(position(&mut still, "Moonlight"), Vec3::new(1.0, 3.0, 7.0));
    }
}

#[test]
fn from_midnight_until_24_is_a_whole_day() {
    let mut app = app(&night(Some(0.0), &[("minutes_per_minute", "3600.0"), ("until", "24.0")]));
    run(&mut app, 1.7);
    let hours = sky_time(&mut app).unwrap();
    assert!(hours > 1.9 && hours < 2.1, "2 s are 2 hours: {hours}");
}

/// Play starts at the hour on the storage camera's clock, with the sky, fog and
/// clouds the Apartment had before it had a time of day, and stops before dawn.
#[test]
fn the_apartments_night_starts_as_it_looked_and_ends_before_dawn() {
    use nos_engine::render::{sky::{Clouds, Sky}, time_of_day::{day_at, time_of}, world_light::environment_of};
    let level = Level::load(&level_path("Apartment")).unwrap();
    let kind = |name: &str| &level.objects.iter().find(|o| o.name == name).unwrap_or_else(|| panic!("no {name}")).kind;
    let (ObjectKind::Sky(sky), ObjectKind::Clouds(clouds)) = (kind("Night Sky"), kind("Clouds")) else { panic!() };
    let hours = time_of(sky).expect("its time of day");
    assert!((hours - (3.0 + 14.0 / 60.0)).abs() < 1e-3, "03:14: {hours}");

    let env = environment_of(&level);
    let day = day_at(hours, sky, &env);
    let near = |a: [f32; 3], b: [f32; 3]| Vec3::from(a).distance(Vec3::from(b)) < 1e-3;
    let fog = day.environment.fog_color.to_srgba();
    assert!(near([fog.red, fog.green, fog.blue], [0.03, 0.035, 0.07]), "{fog:?}");
    assert!(near(day.sky.top, Sky::night().top) && near(day.sky.horizon, Sky::night().horizon));
    assert_eq!(day.disc, 1.0);
    // The moon, straight out of the living room's window, and high enough for
    // its light to end on the living room's floor.
    assert!((day.sky.disc_height - 22.0).abs() < 0.05 && (day.sky.disc_direction.abs() - 180.0).abs() < 0.05, "{:?}", day.sky);
    let tinted = |c: [f32; 3]| [0, 1, 2].map(|i| c[i] * day.clouds[i]);
    assert!(near(tinted(clouds.color), Clouds::default().color) && near(tinted(clouds.dark_color), Clouds::default().dark_color));

    let passing = level.objects.iter().filter_map(|o| o.actor.as_ref()).find(|a| a.class == "NightPassing").expect("the night goes by");
    assert!(!passing.fields.contains_key("light_source"), "the moon's own light shines in, and goes round with it");
    let until: f32 = passing.fields["until"].clone().into_rust().unwrap();
    let end = day_at(until, sky, &env);
    assert_eq!(end.environment.fog_color, day.environment.fog_color, "still full night");
    assert_eq!((end.sky.top, end.sky.horizon, end.disc), (day.sky.top, day.sky.horizon, 1.0));
    for now in [&day, &end] {
        let moon = &now.environment;
        assert!(moon.sun_intensity > 0.0 && moon.sun_shadows, "the moon lights the level");
        assert!(moon.sun_direction.distance(-now.sky.disc_dir()) < 1e-3, "from where it's seen");
        assert!(moon.sun_direction.z < -0.8, "in at the window, which looks out to +Z: {}", moon.sun_direction);
    }
}

/// Lit per pixel, the air in the living room and kitchen shows the moonlight
/// coming in at the window, and the neon is brighter than a screen shows. Not in
/// the bedroom or storage, nor in what the storage camera sees. What lights
/// those rooms without shadows isn't in the air: it'd shine there through walls.
#[test]
fn the_apartments_moonlight_shows_in_the_living_rooms_air() {
    let level = Level::load(&level_path("Apartment")).unwrap();
    let object = |name: &str| level.objects.iter().find(|o| o.name == name).unwrap_or_else(|| panic!("no {name}"));
    let place = |name: &str| Transform::from(&object(name).transform);

    assert!(level.environment.lighting_method.is_none(), "the project's lighting method");
    let ObjectKind::PostProcessVolume(everywhere) = &object("Effect Volume: Everywhere").kind else { panic!() };
    assert_eq!(everywhere.picture.volumetric_fog, None, "no air that light shows up in over the whole level");
    let moon = nos_engine::render::world_light::environment_of(&level).sun_fog_glow;
    assert!(moon > 1.0, "the moon's shaft: {moon}");
    let air = object("Effect Volume: Living");
    let ObjectKind::PostProcessVolume(volume) = &air.kind else { panic!("{:?}", air.kind) };
    assert!(volume.picture.volumetric_fog.is_some_and(|fog| fog > 0.0));
    let at = |place: Vec3| volume.weight_at(&Transform::from(&air.transform).into(), place);
    let eyes = Vec3::Y * 1.65;
    for (room, middle) in [("where play starts", place("Player").translation), ("kitchen", Vec3::new(-2.0, 0.0, -3.3))] {
        assert_eq!(at(middle + eyes), 1.0, "{room}");
    }
    for (room, eye) in [
        ("bedroom door", Vec3::new(1.5, 0.0, 4.0) + eyes),
        ("storage door", Vec3::new(1.5, 0.0, -3.0) + eyes),
        ("storage camera", place("Storage Camera").translation),
    ] {
        assert_eq!(at(eye), 0.0, "{room}");
    }

    for object in &level.objects {
        let (ObjectKind::PointLight { shadows, fog_glow, .. } | ObjectKind::SpotLight { shadows, fog_glow, .. }) = object.kind else {
            continue;
        };
        match object.name.as_str() {
            name if !shadows => assert_eq!(fog_glow, 0.0, "{name}"),
            name => assert!(fog_glow <= 1.0, "{name} {fog_glow}"),
        }
    }

    for name in ["Neon Strip Bedroom", "Neon Strip Kitchen"] {
        let ObjectKind::Primitive { glow, glow_brightness, .. } = object(name).kind else { panic!("{name}") };
        assert!(glow && glow_brightness > 1.0, "{name} {glow_brightness}");
    }
    assert!(object("Neon Sign").look.glow_brightness > 1.0);

    // The sign's light comes from its letters and the line under them: a light
    // on each, right in front of it.
    let sign = place("Neon Sign");
    let lights: Vec<_> = level.objects.iter().filter(|o| o.name.starts_with("Neon Sign Light")).collect();
    assert_eq!(lights.len(), 4, "V, H, S and the underline");
    for light in lights {
        let at = sign.compute_matrix().inverse().transform_point3(Transform::from(&light.transform).translation);
        assert!(at.x.abs() < 0.62 && at.y.abs() < 0.3 && at.z > 0.0 && at.z < 0.25, "{} at {at}", light.name);
    }
}

/// The plant's leaves are cut-outs (glTF MASK), so their shadows have holes.
#[test]
fn the_apartments_plant_has_cut_out_leaves() {
    let file = asset_root().join("Meshes/Living Room/Living Room Props/plant.glb");
    let glb = std::fs::read(file).unwrap();
    // The first part of a .glb is its glTF, as text.
    let length = u32::from_le_bytes(glb[12..16].try_into().unwrap()) as usize;
    let gltf = std::str::from_utf8(&glb[20..20 + length]).unwrap();
    assert!(gltf.contains("\"alphaMode\":\"MASK\""), "{}", &gltf[..200]);
}

#[test]
fn the_prompt_and_e_follow_the_key_bound_to_use() {
    use nos_engine::input_actions::InputActions;
    let mut app = app(&[floor(), player(Vec3::ZERO), hands(), door(&[])]);
    assert_eq!(prompt(&mut app), "[E] Open");
    // Rebound while playing, as an options menu would.
    let mut actions = app.world_mut().resource_mut::<InputActions>();
    assert!(actions.unbind_key("Hands", "Use", KeyCode::KeyE));
    actions.bind_key("Hands", "Use", KeyCode::KeyF, Vec3::X);
    run(&mut app, 0.05);
    assert_eq!(prompt(&mut app), "[F] Open");
    tap(&mut app, KeyCode::KeyE);
    run(&mut app, 1.0);
    assert_eq!(position(&mut app, "Door"), Vec3::new(0.0, 1.1, -2.0), "E does nothing now");
    tap(&mut app, KeyCode::KeyF);
    assert_eq!(prompt(&mut app), "[F] Close");
}

/// The Apartment's keys are its project's (Project Settings > Input), not its
/// classes': without the file, W walks nowhere and E opens nothing.
#[test]
fn the_apartments_keys_come_from_its_project() {
    use nos_engine::input_actions::{InputActions, InputKey};
    let project = ProjectSettings::load(&project_file());
    let contexts: Vec<_> = project.input.contexts.iter().map(|c| (c.name.as_str(), c.on_at_start)).collect();
    assert_eq!(
        contexts,
        [("Player", true), ("Hands", true), ("Flashlight", true), ("ScreenOptions", true), ("RoomSwitch", false)]
    );
    let bindings = project.input.contexts.iter().flat_map(|c| &c.bindings);
    for binding in bindings {
        assert!(InputKey::from_name(&binding.key).is_some(), "{} is a key", binding.key);
    }
    assert!(InputActions::default().add_project_input(&project.input).is_empty(), "every key is used");

    // Played with the file: W walks, E opens.
    let mut app = app(&[floor(), player(Vec3::ZERO), hands(), door(&[])]);
    tap(&mut app, KeyCode::KeyE);
    run(&mut app, 1.0);
    assert!(position(&mut app, "Door").distance(Vec3::new(0.0, 1.1, -2.0)) > 0.1, "E opens");
    let actions = app.world().resource::<InputActions>();
    assert_eq!(actions.keys_for_action("Move").len(), 4);
    assert_eq!(actions.binding_value("Player", "Look", InputKey::from_name("MouseXY").unwrap()), Some(Vec3::new(1.0, 1.0, 0.0)));

    // Without it: the classes bind no key of their own.
    let mut app = test_app_with(60.0, GamePlugin);
    app.world_mut().spawn(player_camera());
    for object in [floor(), player(Vec3::ZERO), hands(), door(&[]), flashlight()] {
        spawn_object(app.world_mut(), &object);
    }
    run(&mut app, 0.3);
    walk(&mut app, 0.5);
    tap(&mut app, KeyCode::KeyE);
    run(&mut app, 1.0);
    let player = position(&mut app, "Player");
    assert!(player.distance(Vec3::ZERO) < 0.01, "W walks nowhere: {player}");
    assert_eq!(position(&mut app, "Door"), Vec3::new(0.0, 1.1, -2.0), "E opens nothing");
    assert!(app.world().resource::<InputActions>().keys_for_action("Use").is_empty());
    let registry = app.world().resource::<ActorRegistry>();
    let key_fields: Vec<_> = ["PlayerCharacter", "Hands", "Flashlight", "ScreenOptions"]
        .iter()
        .flat_map(|class| registry.0[*class].defaults.iter().map(move |(f, _)| format!("{class}.{f}")))
        .filter(|f| f.ends_with("key"))
        .collect();
    assert!(key_fields.is_empty(), "keys left in the classes: {key_fields:?}");
}

#[test]
fn number_keys_switch_between_copies_of_a_room() {
    let switch = LevelObjectData::new("Keys", Transform::IDENTITY, ObjectKind::Empty)
        .with_actor(actor("RoomSwitch", &[("spacing", "10.0")]));
    let mut app = app(&[floor(), player(Vec3::X), switch]);
    for (key, x) in [(KeyCode::Digit2, 11.0), (KeyCode::Digit1, 1.0), (KeyCode::Digit7, 1.0)] {
        tap(&mut app, key);
        let at = position(&mut app, "Player");
        assert!(at.distance(Vec3::X * x) < 0.01, "{key:?}: {at}");
    }
}

#[test]
fn every_game_class_has_editable_fields() {
    let mut app = App::new();
    app.add_plugins(GamePlugin);
    let registry = app.world().resource::<ActorRegistry>();
    let door = &registry.0["Door"].defaults;
    let names: Vec<_> = door.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, ["angle", "close_sound", "hinge", "key", "locked", "locked_sound", "noise_loudness", "open_sound", "speed", "unlock_sound"]);
    let music = registry.0["Music"].defaults.iter().map(|(name, _)| name.as_str()).collect::<Vec<_>>();
    assert!(music.contains(&"calm_layer") && music.contains(&"stinger_ducks_to"), "{music:?}");
    assert!(registry.0.values().all(|class| !class.defaults.is_empty()));
}

#[test]
fn every_sound_in_the_assets_can_be_played() {
    assert!(check_sounds(&asset_root().join("Sounds")) > 20);
}

#[test]
fn every_prefab_can_be_placed() {
    fn prefabs(dir: &std::path::Path, found: &mut Vec<std::path::PathBuf>) {
        for path in std::fs::read_dir(dir).unwrap().flatten().map(|e| e.path()) {
            if path.is_dir() {
                prefabs(&path, found);
            } else if path.to_string_lossy().ends_with(&format!(".{PREFAB_EXTENSION}")) {
                found.push(path);
            }
        }
    }
    let root = asset_root();
    let mut files = Vec::new();
    prefabs(&root, &mut files);
    for file in &files {
        for object in &mut Prefab::load(file).unwrap().objects {
            for path in object.asset_paths_mut() {
                let exists = !path.contains('/') || root.join(&*path).exists();
                assert!(exists, "{} uses {path}", file.display());
            }
        }
    }
    assert!(files.len() > 20);
}

#[test]
fn every_apartment_sound_plays_in_one_of_its_groups() {
    // Project Settings > Sound: the Apartment's groups, Effects the default.
    let project = ProjectSettings::load(&project_file()).sound;
    assert_eq!(project.group_names(), ["Effects", "Ambience", "Music", "Voice", "Interface"]);
    assert_eq!(project.find_group("").map(|g| g.name.as_str()), Some("Effects"), "a sound in none plays in Effects");
    let ambience = project.group("Ambience");
    assert!(ambience.reverb && ambience.outdoors, "wind and rain heard as outside, as before groups were the game's");
    assert!(!project.group("Music").reverb && !project.group("Interface").reverb, "no echo on music and the interface");

    fn files(dir: &std::path::Path, found: &mut Vec<std::path::PathBuf>) {
        for path in std::fs::read_dir(dir).unwrap().flatten().map(|e| e.path()) {
            if path.is_dir() {
                files(&path, found);
            } else if path.to_string_lossy().ends_with(&format!(".{PREFAB_EXTENSION}")) {
                found.push(path);
            }
        }
    }
    let mut prefabs = Vec::new();
    files(&asset_root(), &mut prefabs);
    let mut objects: Vec<LevelObjectData> = prefabs.iter().flat_map(|file| Prefab::load(file).unwrap().objects).collect();
    objects.extend(Level::load(&level_path("Apartment")).unwrap().objects);
    let mut sounds = 0;
    for object in &objects {
        // Its own kind, and its components' (the fridge's hum).
        let kinds = std::iter::once((&object.name, &object.kind)).chain(object.components.iter().map(|c| (&c.name, &c.kind)));
        for (name, kind) in kinds {
            if let ObjectKind::Sound(source) = kind {
                assert!(project.find_group(&source.group).is_some(), "{name} plays in \"{}\", not a group of the Apartment", source.group);
                sounds += 1;
            }
        }
    }
    assert!(sounds > 10, "{sounds} sounds");
    let rain = objects.iter().find_map(|o| match &o.kind {
        ObjectKind::Sound(source) if o.name == "Sound: Rain" => Some(source.group.clone()),
        _ => None,
    });
    assert_eq!(rain.as_deref(), Some("Ambience"), "saved before groups were the game's (bus: Ambience), still read");
}

#[test]
fn apartment_widgets_are_made_from_code() {
    // The engine reads no widget files any more (roadmap item 16, part 5).
    fn widget_files(dir: &std::path::Path, found: &mut Vec<std::path::PathBuf>) {
        for path in std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()) {
            if path.is_dir() {
                widget_files(&path, found);
            } else if path.to_string_lossy().ends_with(".widget.ron") {
                found.push(path);
            }
        }
    }
    let mut files = Vec::new();
    widget_files(&asset_root(), &mut files);
    assert!(files.is_empty(), "widget files left: {files:?}");

    // The Apartment's own widgets are made by its classes: no camera, panel,
    // World Settings or class field in its level names a widget file, and each
    // panel has a class that fills it.
    let text = std::fs::read_to_string(level_path("Apartment")).unwrap();
    assert!(!text.contains(".widget.ron") && !text.contains("screen_widgets"), "the level names a widget file");
    let level = Level::load(&level_path("Apartment")).unwrap();
    for object in &level.objects {
        if let ObjectKind::Panel(_) = &object.kind {
            assert!(object.actor.is_some(), "{} has a class that fills it", object.name);
        }
    }
}

/// A player's settings file of the test's own, gone before and after.
fn settings_file(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("test_level_settings_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir.join(nos_engine::settings::USER_SETTINGS_FILE)
}

/// A 2560 x 1440 monitor that can also be switched to 1280 x 720 and 1920 x 1080.
fn monitor() -> impl Bundle {
    use bevy::window::{Monitor, PrimaryMonitor, VideoMode};
    let mode = |w, h| VideoMode { physical_size: UVec2::new(w, h), bit_depth: 32, refresh_rate_millihertz: 60_000 };
    let monitor = Monitor {
        name: None,
        physical_width: 2560,
        physical_height: 1440,
        physical_position: IVec2::ZERO,
        refresh_rate_millihertz: Some(60_000),
        scale_factor: 1.0,
        video_modes: vec![mode(2560, 1440), mode(1920, 1080), mode(1280, 720)],
    };
    (monitor, PrimaryMonitor)
}

#[test]
fn cpp_settings_are_chosen_applied_and_saved() {
    use nos_engine::settings::{ScreenSettings, UserSettings};
    let file = settings_file("probe");
    let mut app = test_app_with(60.0, GamePlugin);
    app.add_cpp_game(settings_probe_test_classes);
    app.insert_resource(UserSettings::new(ScreenSettings::default(), Some(file.clone())));
    app.world_mut().spawn(monitor());
    let probe = LevelObjectData::new("Probe", Transform::IDENTITY, ObjectKind::Empty).with_actor(actor("SettingsProbe", &[]));
    let probe = spawn_object(app.world_mut(), &probe);
    run(&mut app, 0.1);

    let mut tags = app.world().get::<nos_engine::level::Tags>(probe).map(|t| t.0.clone()).unwrap_or_default();
    tags.sort();
    assert_eq!(tags, ["Chosen", "Clamped", "Desktop", "Kept", "Reset", "Saved", "Supported"]);
    let wanted = ScreenSettings {
        resolution: UVec2::new(1920, 1080),
        window_mode: WindowMode::Borderless,
        frame_rate_limit: 60.0,
        vsync: false,
        render_scale: 0.4,
        tone_mapping: false,
        bloom_quality: EffectQuality::High,
        ambient_occlusion_quality: EffectQuality::Low,
        volumetric_fog_quality: EffectQuality::Off,
        material_quality: nos_engine::material::MaterialQuality::High,
    };
    let settings = app.world().resource::<UserSettings>();
    assert_eq!(settings.applied(), &wanted, "applied from C++");
    assert_eq!(settings.chosen(), &ScreenSettings::default(), "reset, not applied");
    let next_time = UserSettings::new(ScreenSettings::default(), Some(file.clone()));
    assert_eq!(next_time.applied(), &wanted, "apply saved them for next time");
    let volumes = next_time.applied_volumes();
    assert_eq!((volumes.master, volumes.group("Music")), (0.5, 0.25), "the volumes too, beside them");
    let values = next_time.values();
    assert_eq!((values.number("mouse_speed"), values.flag("invert_mouse")), (Some(1.5), Some(true)));
    assert_eq!(values.text("language"), Some("Deutsch"));
    let _ = std::fs::remove_dir_all(file.parent().unwrap());
}

#[test]
fn apartment_screen_options_change_the_players_settings() {
    use nos_engine::settings::{ScreenSettings, UserSettings};
    let file = settings_file("options");
    let mut app = game_app(GamePlugin);
    app.insert_resource(UserSettings::new(ScreenSettings::default(), Some(file.clone())));
    app.world_mut().spawn(monitor());
    let options = LevelObjectData::new("Screen Options", Transform::IDENTITY, ObjectKind::Empty)
        .with_actor(actor("ScreenOptions", &[("scales", "\"1 0.5 0.4\"")]));
    spawn_object(app.world_mut(), &options);
    run(&mut app, 0.1);
    let applied = |app: &App| app.world().resource::<UserSettings>().applied().clone();

    tap(&mut app, KeyCode::F10);
    assert_eq!(applied(&app).render_scale, 0.5);
    tap(&mut app, KeyCode::F10);
    tap(&mut app, KeyCode::F10);
    assert_eq!(applied(&app).render_scale, 1.0, "round to the first again");

    key(&mut app, KeyCode::AltLeft, ButtonState::Pressed);
    tap(&mut app, KeyCode::Enter);
    key(&mut app, KeyCode::AltLeft, ButtonState::Released);
    run(&mut app, 0.05);
    assert_eq!(applied(&app).window_mode, WindowMode::Borderless);
    tap(&mut app, KeyCode::Enter);
    assert_eq!(applied(&app).window_mode, WindowMode::Borderless, "Enter alone does nothing");

    // Window sizes the monitor has, smaller than it: 1280 x 720, 1920 x 1080.
    tap(&mut app, KeyCode::F11);
    assert_eq!((applied(&app).window_mode, applied(&app).resolution), (WindowMode::Windowed, UVec2::new(1920, 1080)));
    tap(&mut app, KeyCode::F11);
    assert_eq!(applied(&app).resolution, UVec2::new(1280, 720), "round to the smallest");

    let saved = UserSettings::new(ScreenSettings::default(), Some(file.clone()));
    assert_eq!(saved.applied(), &applied(&app), "each change is saved for the player");
    let _ = std::fs::remove_dir_all(file.parent().unwrap());
}

/// The game's window: whether the mouse is taken, and its cursor shows.
fn mouse(app: &mut App) -> (bool, bool) {
    use bevy::window::{CursorGrabMode, PrimaryWindow};
    let mut windows = app.world_mut().query_filtered::<&Window, With<PrimaryWindow>>();
    let window = windows.single(app.world()).unwrap();
    (window.cursor_options.grab_mode != CursorGrabMode::None, window.cursor_options.visible)
}

#[test]
fn cpp_input_modes_share_the_mouse_and_keys() {
    use bevy::window::PrimaryWindow;
    let mut app = game_app(GamePlugin);
    app.add_cpp_game(input_probe_test_classes);
    app.world_mut().spawn((Window::default(), PrimaryWindow));
    app.world_mut().spawn(player_camera());
    spawn_object(app.world_mut(), &floor());
    spawn_object(app.world_mut(), &player(Vec3::ZERO));
    let probe = LevelObjectData::new("Probe", Transform::IDENTITY, ObjectKind::Empty).with_actor(actor("InputProbe", &[]));
    let probe = spawn_object(app.world_mut(), &probe);
    let tags = |app: &App| {
        let mut tags = app.world().get::<nos_engine::level::Tags>(probe).map(|t| t.0.clone()).unwrap_or_default();
        tags.sort();
        tags
    };
    run(&mut app, 0.1);
    assert_eq!(tags(&app), ["Captured", "CursorHidden", "CursorShown", "Freed", "StartsInGame", "Widgets"]);
    assert_eq!(mouse(&mut app), (false, true), "the mouse free for widgets, its cursor showing");

    // Only widgets get the keys: the game reads none, the player doesn't walk,
    // and a click doesn't take the mouse.
    key(&mut app, KeyCode::KeyW, ButtonState::Pressed);
    let click = |app: &mut App, state| {
        let window = app.world_mut().query_filtered::<Entity, With<PrimaryWindow>>().single(app.world()).unwrap();
        app.world_mut().send_event(bevy::input::mouse::MouseButtonInput { button: MouseButton::Left, state, window });
    };
    click(&mut app, ButtonState::Pressed);
    run(&mut app, 0.1);
    click(&mut app, ButtonState::Released);
    run(&mut app, 0.1);
    assert_eq!(mouse(&mut app), (false, true), "kept free");
    assert!(position(&mut app, "Player").length() < 0.01, "W is the menu's");
    assert!(!tags(&app).contains(&"SawW".to_string()));

    // The game's mode back: the mouse taken again; W, held since, stays up
    // (even as the keyboard repeats it) until it's pressed again.
    run(&mut app, 0.5);
    assert!(tags(&app).contains(&"Game".to_string()));
    assert_eq!(mouse(&mut app), (true, false));
    key(&mut app, KeyCode::KeyW, ButtonState::Pressed);
    run(&mut app, 0.2);
    assert!(!tags(&app).contains(&"SawW".to_string()), "W held through the change");
    assert!(position(&mut app, "Player").length() < 0.01);
    key(&mut app, KeyCode::KeyW, ButtonState::Released);
    run(&mut app, 0.05);
    walk(&mut app, 0.3);
    assert!(tags(&app).contains(&"SawW".to_string()), "pressed again, it's the game's");
    assert!(position(&mut app, "Player").z < -0.1, "and the player walks");

    // A held E let go of from C++ is seen once.
    key(&mut app, KeyCode::KeyE, ButtonState::Pressed);
    run(&mut app, 0.3);
    key(&mut app, KeyCode::KeyE, ButtonState::Released);
    run(&mut app, 0.05);
    let seen: Vec<String> = tags(&app).into_iter().filter(|t| t.starts_with("SawE")).collect();
    assert_eq!(seen, ["SawE1"]);

    stop(&mut app);
    assert_eq!(mouse(&mut app), (false, true), "free when play stops");
}

#[test]
fn apartment_options_menu_changes_the_players_settings() {
    use bevy::window::PrimaryWindow;
    use nos_engine::{
        player::{InputMode, PlayerInput},
        settings::{ScreenSettings, UserSettings},
        widget::{ElementKind, TextCommit, WidgetEvent, WidgetPlugin, WidgetSays, WidgetValue},
    };
    let file = settings_file("menu");
    let mut app = game_app((GamePlugin, WidgetPlugin));
    app.insert_resource(UserSettings::new(ScreenSettings::default(), Some(file.clone())));
    app.world_mut().spawn(monitor());
    app.world_mut().spawn((Window::default(), PrimaryWindow));
    let options = LevelObjectData::new("Screen Options", Transform::IDENTITY, ObjectKind::Empty)
        .with_actor(actor("ScreenOptions", &[("scales", "\"1 0.5 0.4\"")]));
    spawn_object(app.world_mut(), &options);
    run(&mut app, 0.1);
    let applied = |app: &App| app.world().resource::<UserSettings>().applied().clone();
    let shown = |app: &mut App| element(app, "Options").unwrap().1.visible;
    let mode = |app: &App| app.world().resource::<PlayerInput>().mode;
    assert!(!shown(&mut app), "closed as play starts");

    // Tab opens it: the mouse for the menu, the keys for nothing else.
    tap(&mut app, KeyCode::Tab);
    assert!(shown(&mut app));
    assert_eq!(mode(&app), InputMode::Widgets);
    assert!(app.world().resource::<PlayerInput>().show_mouse_cursor);
    run(&mut app, 0.05);
    assert_eq!(mouse(&mut app), (false, true));
    tap(&mut app, KeyCode::F10);
    assert_eq!(applied(&app).render_scale, 1.0, "F10 is the game's, not the menu's");

    // The controls show what's chosen, and change it.
    let (vsync, check) = element(&mut app, "Vsync").unwrap();
    assert!(matches!(check.kind, ElementKind::CheckBox(ref l) if l.checked));
    let (scale, slider) = element(&mut app, "RenderScale").unwrap();
    assert!(matches!(slider.kind, ElementKind::Slider(ref l) if (l.min, l.max, l.step, l.value) == (0.25, 1.0, 0.05, 1.0)));
    let used = |app: &mut App, name: &str, says: WidgetSays| {
        let (control, _) = element(app, name).unwrap();
        app.world_mut().send_event(WidgetEvent { widget: Entity::PLACEHOLDER, part: String::new(), says, element: Some(control) });
        run(app, 0.05);
    };
    let _ = (vsync, scale);
    used(&mut app, "Vsync", WidgetSays::Changed(WidgetValue::Checked(false)));
    assert!(!applied(&app).vsync);
    used(&mut app, "FullScreen", WidgetSays::Changed(WidgetValue::Checked(true)));
    assert_eq!(applied(&app).window_mode, WindowMode::Borderless);
    used(&mut app, "RenderScale", WidgetSays::Changed(WidgetValue::Number(0.5)));
    assert_eq!(applied(&app).render_scale, 0.5);
    used(&mut app, "FpsLimit", WidgetSays::Committed("60".into(), TextCommit::Enter));
    assert_eq!(applied(&app).frame_rate_limit, 60.0);
    used(&mut app, "FpsLimit", WidgetSays::Committed("ABC".into(), TextCommit::FocusLost));
    assert_eq!(applied(&app).frame_rate_limit, 60.0, "not a number: as it was");
    assert_eq!(text_of(&mut app, "FpsLimit"), "60", "and shown as it was");
    used(&mut app, "FpsLimit", WidgetSays::Committed(String::new(), TextCommit::Enter));
    assert_eq!(applied(&app).frame_rate_limit, 0.0, "empty for no limit");
    // A window size from the list: in a window that size.
    let click = |app: &mut App, name: &str| {
        let (button, _) = element(app, name).unwrap();
        let says = WidgetSays::Clicked;
        app.world_mut().send_event(WidgetEvent { widget: Entity::PLACEHOLDER, part: String::new(), says, element: Some(button) });
        run(app, 0.05);
    };
    click(&mut app, "Size 1280 X 720");
    assert_eq!((applied(&app).window_mode, applied(&app).resolution), (WindowMode::Windowed, UVec2::new(1280, 720)));
    assert!(matches!(element(&mut app, "FullScreen").unwrap().1.kind, ElementKind::CheckBox(ref l) if !l.checked));

    // BACK closes it and gives the game its mouse and keys back.
    click(&mut app, "Back");
    assert!(!shown(&mut app));
    assert_eq!(mode(&app), InputMode::Game);
    run(&mut app, 0.05);
    assert_eq!(mouse(&mut app).0, true, "the mouse taken again");
    tap(&mut app, KeyCode::F10);
    assert_eq!(applied(&app).render_scale, 0.4, "the keys work again");

    let saved = UserSettings::new(ScreenSettings::default(), Some(file.clone()));
    assert_eq!(saved.applied(), &applied(&app), "each change is saved for the player");
    let _ = std::fs::remove_dir_all(file.parent().unwrap());
}

/// The options menu's TONE MAPPING, BLOOM, AMBIENT OCCLUSION and VOLUMETRIC FOG, listed only for a game lit per pixel.
#[test]
fn apartment_options_menu_has_the_per_pixel_effects_when_asked() {
    use nos_engine::{
        settings::{ScreenSettings, UserSettings},
        widget::{ElementKind, WidgetEvent, WidgetPlugin, WidgetSays, WidgetValue},
    };
    let with = |fields: &[(&str, &str)]| {
        let mut app = game_app((GamePlugin, WidgetPlugin));
        app.insert_resource(UserSettings::new(ScreenSettings::default(), None));
        let options = LevelObjectData::new("Screen Options", Transform::IDENTITY, ObjectKind::Empty)
            .with_actor(actor("ScreenOptions", fields));
        spawn_object(app.world_mut(), &options);
        run(&mut app, 0.1);
        app
    };
    let mut app = with(&[("start_open", "true")]);
    for name in ["ToneMapping", "Bloom", "Occlusion", "Fog"] {
        assert!(element(&mut app, name).is_none(), "{name} would change nothing");
    }

    let mut app = with(&[("start_open", "true"), ("per_pixel_options", "true")]);
    let used = |app: &mut App, name: &str, says: WidgetSays| {
        let (control, _) = element(app, name).unwrap();
        app.world_mut().send_event(WidgetEvent { widget: Entity::PLACEHOLDER, part: String::new(), says, element: Some(control) });
        run(app, 0.05);
        let applied = app.world().resource::<UserSettings>().applied();
        (applied.tone_mapping, applied.bloom_quality)
    };
    assert!(matches!(element(&mut app, "ToneMapping").unwrap().1.kind, ElementKind::CheckBox(ref l) if l.checked));
    assert_eq!(text_of(&mut app, "BloomQuality"), "MEDIUM");
    let off = WidgetSays::Changed(WidgetValue::Checked(false));
    assert_eq!(used(&mut app, "ToneMapping", off), (false, EffectQuality::Medium));
    for (quality, name) in [(EffectQuality::High, "HIGH"), (EffectQuality::Off, "OFF"), (EffectQuality::Low, "LOW")] {
        assert_eq!(used(&mut app, "Bloom", WidgetSays::Clicked), (false, quality));
        assert_eq!(text_of(&mut app, "BloomQuality"), name);
    }
    for (quality, name) in [(EffectQuality::High, "HIGH"), (EffectQuality::Off, "OFF")] {
        assert_eq!(used(&mut app, "Occlusion", WidgetSays::Clicked), (false, EffectQuality::Low), "bloom stays");
        assert_eq!(app.world().resource::<UserSettings>().applied().ambient_occlusion_quality, quality);
        assert_eq!(text_of(&mut app, "OcclusionQuality"), name);
    }
    for (quality, name) in [(EffectQuality::High, "HIGH"), (EffectQuality::Off, "OFF")] {
        assert_eq!(used(&mut app, "Fog", WidgetSays::Clicked), (false, EffectQuality::Low), "bloom stays");
        let applied = app.world().resource::<UserSettings>().applied();
        assert_eq!((applied.volumetric_fog_quality, applied.ambient_occlusion_quality), (quality, EffectQuality::Off));
        assert_eq!(text_of(&mut app, "FogQuality"), name);
    }
}

/// The options menu's MATERIALS goes on to the next Material Quality with each click (Low,
/// Medium, High, then Low again), in either lighting method: what the kitchen sink's
/// shine (Steel Shine's By Quality block) is drawn by.
#[test]
fn apartment_options_menu_chooses_the_material_quality() {
    use nos_engine::{
        material::MaterialQuality,
        settings::{ScreenSettings, UserSettings},
        widget::{WidgetEvent, WidgetPlugin, WidgetSays},
    };
    let mut app = game_app((GamePlugin, WidgetPlugin));
    app.insert_resource(UserSettings::new(ScreenSettings::default(), None));
    let options = LevelObjectData::new("Screen Options", Transform::IDENTITY, ObjectKind::Empty).with_actor(actor("ScreenOptions", &[("start_open", "true")]));
    spawn_object(app.world_mut(), &options);
    run(&mut app, 0.1);
    assert_eq!(text_of(&mut app, "MaterialsQuality"), "HIGH");
    for (quality, name) in [(MaterialQuality::Low, "LOW"), (MaterialQuality::Medium, "MEDIUM"), (MaterialQuality::High, "HIGH")] {
        let (control, _) = element(&mut app, "Materials").unwrap();
        app.world_mut().send_event(WidgetEvent { widget: Entity::PLACEHOLDER, part: String::new(), says: WidgetSays::Clicked, element: Some(control) });
        run(&mut app, 0.05);
        assert_eq!(app.world().resource::<UserSettings>().applied().material_quality, quality, "applied");
        assert_eq!(text_of(&mut app, "MaterialsQuality"), name);
    }
}

/// The options menu's SOUND sliders (a tab beside CONTROLS) set the player's
/// volumes (the whole and a group's, heard at once), and the options' MOUSE SPEED
/// and INVERT MOUSE their mouse settings, which the PlayerCharacter turns by: all
/// kept for the next run, in the player's file beside the screen's. Opened again,
/// the menu shows them.
#[test]
fn apartment_options_menu_keeps_the_players_volumes_and_mouse() {
    use bevy::input::mouse::MouseMotion;
    use nos_engine::{
        settings::{ScreenSettings, UserSettings, GAME_SETTINGS_FILE},
        widget::{ElementKind, WidgetEvent, WidgetPlugin, WidgetSays, WidgetValue},
    };
    let file = settings_file("sound_and_mouse");
    let start = |file: &std::path::Path| {
        let mut app = game_app((GamePlugin, WidgetPlugin));
        app.insert_resource(UserSettings::new(ScreenSettings::default(), Some(file.to_path_buf())));
        app.world_mut().spawn(monitor());
        app.world_mut().spawn(player_camera());
        spawn_object(app.world_mut(), &floor());
        spawn_object(app.world_mut(), &player(Vec3::ZERO));
        let options = LevelObjectData::new("Screen Options", Transform::IDENTITY, ObjectKind::Empty)
            .with_actor(actor("ScreenOptions", &[("start_open", "true")]));
        spawn_object(app.world_mut(), &options);
        run(&mut app, 0.1);
        app
    };
    let used = |app: &mut App, name: &str, says: WidgetSays| {
        let (control, _) = element(app, name).unwrap();
        app.world_mut().send_event(WidgetEvent { widget: Entity::PLACEHOLDER, part: String::new(), says, element: Some(control) });
        run(app, 0.05);
    };
    let slider = |app: &mut App, name: &str| match element(app, name).unwrap().1.kind {
        ElementKind::Slider(ref s) => (s.min, s.max, s.value),
        _ => panic!("{name} isn't a slider"),
    };
    let checked = |app: &mut App, name: &str| matches!(element(app, name).unwrap().1.kind, ElementKind::CheckBox(ref c) if c.checked);

    let mut app = start(&file);
    assert!(element(&mut app, "Sound").is_none() && element(&mut app, "Controls").unwrap().1.visible, "CONTROLS first");
    used(&mut app, "Tab SOUND", WidgetSays::Clicked);
    assert!(element(&mut app, "Sound").unwrap().1.visible, "in CONTROLS' place");
    assert!(element(&mut app, "Controls").is_none() && element(&mut app, "Key FORWARD").is_none());
    for name in ["Volume VOLUME", "Volume MUSIC", "Volume EFFECTS", "Volume AMBIENCE", "Volume VOICES"] {
        assert_eq!(slider(&mut app, name), (0.0, 1.0, 1.0), "{name}: full as nothing's chosen");
    }
    assert_eq!(slider(&mut app, "MouseSpeed"), (0.25, 3.0, 1.0));
    assert!(!checked(&mut app, "InvertMouse"));

    used(&mut app, "Volume VOLUME", WidgetSays::Changed(WidgetValue::Number(0.5)));
    used(&mut app, "Volume MUSIC", WidgetSays::Changed(WidgetValue::Number(0.25)));
    let heard = app.world().resource::<UserSettings>().applied_volumes().clone();
    assert_eq!((heard.master, heard.group("Music"), heard.group("Voice")), (0.5, 0.25, 1.0), "heard at once");
    used(&mut app, "MouseSpeed", WidgetSays::Changed(WidgetValue::Number(2.0)));
    used(&mut app, "InvertMouse", WidgetSays::Changed(WidgetValue::Checked(true)));
    assert!(file.with_file_name(GAME_SETTINGS_FILE).exists(), "saved at once");

    // Back in the game, the mouse turns twice as fast, and away looks down.
    used(&mut app, "Back", WidgetSays::Clicked);
    run(&mut app, 0.05);
    let pitch = |app: &mut App| app.world_mut().query_filtered::<&Pawn, With<PlayerController>>().single(app.world()).unwrap().pitch;
    let before = pitch(&mut app);
    app.world_mut().send_event(MouseMotion { delta: Vec2::new(0.0, -100.0) });
    app.update();
    let turned = pitch(&mut app) - before;
    assert!((turned + 0.5).abs() < 1e-4, "2 x 0.0025 a pixel, inverted: {turned}");

    // The next run starts with them, and the menu shows them.
    let mut app = start(&file);
    let heard = app.world().resource::<UserSettings>().applied_volumes().clone();
    assert_eq!((heard.master, heard.group("Music")), (0.5, 0.25));
    used(&mut app, "Tab SOUND", WidgetSays::Clicked);
    assert_eq!(slider(&mut app, "Volume VOLUME").2, 0.5);
    assert_eq!(slider(&mut app, "Volume MUSIC").2, 0.25);
    assert_eq!(slider(&mut app, "MouseSpeed").2, 2.0);
    assert!(checked(&mut app, "InvertMouse"));
    used(&mut app, "Tab CONTROLS", WidgetSays::Clicked);
    assert_eq!(text_of(&mut app, "Key OPTIONS"), "TAB", "CONTROLS back");
    assert!(element(&mut app, "Sound").is_none());

    // Open on SOUND as play starts (for a picture).
    let mut app = game_app((GamePlugin, WidgetPlugin));
    let fields = [("start_open", "true"), ("start_on_sound", "true")];
    let options = LevelObjectData::new("Screen Options", Transform::IDENTITY, ObjectKind::Empty).with_actor(actor("ScreenOptions", &fields));
    spawn_object(app.world_mut(), &options);
    run(&mut app, 0.1);
    assert!(element(&mut app, "Sound").unwrap().1.visible && element(&mut app, "Controls").is_none());

    // A game that lists no volumes and names no mouse settings has none of them.
    let mut app = game_app((GamePlugin, WidgetPlugin));
    let fields = [("start_open", "true"), ("volumes", "\"\""), ("mouse_speed_setting", "\"\""), ("invert_mouse_setting", "\"\"")];
    let options = LevelObjectData::new("Screen Options", Transform::IDENTITY, ObjectKind::Empty).with_actor(actor("ScreenOptions", &fields));
    spawn_object(app.world_mut(), &options);
    run(&mut app, 0.1);
    assert!(element(&mut app, "Tab SOUND").is_none() && element(&mut app, "MouseSpeed").is_none());
    assert!(element(&mut app, "InvertMouse").is_none() && element(&mut app, "Key FORWARD").is_some());
    let _ = std::fs::remove_dir_all(file.parent().unwrap());
}

/// The Apartment's PlayerCharacter frees the mouse with Esc and takes it back
/// with a click, as its own actions: the engine does neither by itself.
#[test]
fn the_players_esc_frees_the_mouse_and_a_click_takes_it_back() {
    use bevy::{input::mouse::MouseButtonInput, window::PrimaryWindow};
    let mut app = game_app(GamePlugin);
    let window = app.world_mut().spawn((Window::default(), PrimaryWindow)).id();
    app.world_mut().spawn(player_camera());
    spawn_object(app.world_mut(), &floor());
    spawn_object(app.world_mut(), &player(Vec3::ZERO));
    run(&mut app, 0.1);
    assert_eq!(mouse(&mut app), (true, false), "taken as play starts");
    tap(&mut app, KeyCode::Escape);
    assert_eq!(mouse(&mut app), (false, true), "Esc frees it, the cursor showing");
    walk(&mut app, 0.3);
    assert!(position(&mut app, "Player").z < -0.1, "the keys are still the game's");
    for state in [ButtonState::Pressed, ButtonState::Released] {
        app.world_mut().send_event(MouseButtonInput { button: MouseButton::Left, state, window });
        run(&mut app, 0.05);
    }
    assert_eq!(mouse(&mut app), (true, false), "a click takes it back");

    // Without the class, nothing frees it.
    let mut app = game_app(GamePlugin);
    app.world_mut().spawn((Window::default(), PrimaryWindow));
    spawn_object(app.world_mut(), &floor());
    spawn_object(app.world_mut(), &LevelObjectData::new("Player", Transform::IDENTITY, ObjectKind::Player));
    run(&mut app, 0.1);
    tap(&mut app, KeyCode::Escape);
    assert_eq!(mouse(&mut app), (true, false), "the engine reads no Esc");
}

/// The options menu's CONTROLS: an action's key changed by clicking it and
/// pressing the new one, Escape cancelling; the key pressed doesn't do its action.
#[test]
fn apartment_options_menu_rebinds_keys() {
    use bevy::window::PrimaryWindow;
    use nos_engine::widget::{WidgetEvent, WidgetPlugin, WidgetSays};
    let mut app = game_app((GamePlugin, WidgetPlugin));
    app.world_mut().spawn(monitor());
    app.world_mut().spawn((Window::default(), PrimaryWindow));
    app.world_mut().spawn(player_camera());
    spawn_object(app.world_mut(), &floor());
    spawn_object(app.world_mut(), &player(Vec3::ZERO));
    spawn_object(app.world_mut(), &hands());
    let options = LevelObjectData::new("Screen Options", Transform::IDENTITY, ObjectKind::Empty)
        .with_actor(actor("ScreenOptions", &[]));
    spawn_object(app.world_mut(), &options);
    run(&mut app, 0.1);
    let click = |app: &mut App, name: &str| {
        let (button, _) = element(app, name).unwrap();
        let says = WidgetSays::Clicked;
        app.world_mut().send_event(WidgetEvent { widget: Entity::PLACEHOLDER, part: String::new(), says, element: Some(button) });
        run(app, 0.05);
    };
    let arm = |app: &mut App| app.world_mut().query::<&PlayerController>().single(app.world()).unwrap().arm_length;

    tap(&mut app, KeyCode::Tab);
    assert!(element(&mut app, "Controls").unwrap().1.visible, "beside the options");
    assert_eq!(text_of(&mut app, "Key FORWARD"), "W");
    assert_eq!(text_of(&mut app, "Key RIGHT"), "D");
    assert_eq!(text_of(&mut app, "Key RUN"), "SHIFT");
    assert_eq!(text_of(&mut app, "Key USE"), "E");
    assert_eq!(text_of(&mut app, "Key OPTIONS"), "TAB");

    // FORWARD to Up: W walks no more, the other Move keys stay.
    click(&mut app, "Rebind FORWARD");
    assert_eq!(text_of(&mut app, "Key FORWARD"), "PRESS A KEY");
    tap(&mut app, KeyCode::ArrowUp);
    assert_eq!(text_of(&mut app, "Key FORWARD"), "UP");
    assert_eq!(text_of(&mut app, "Key BACK"), "S");
    // Escape cancels: RUN is still Shift.
    click(&mut app, "Rebind RUN");
    tap(&mut app, KeyCode::Escape);
    assert_eq!(text_of(&mut app, "Key RUN"), "SHIFT");
    // VIEW to Q, still held as the menu closes: it doesn't switch the view.
    click(&mut app, "Rebind VIEW");
    key(&mut app, KeyCode::KeyQ, ButtonState::Pressed);
    run(&mut app, 0.05);
    assert_eq!(text_of(&mut app, "Key VIEW"), "Q");
    assert_eq!(arm(&mut app), 0.0, "the key chosen doesn't do its action");
    click(&mut app, "Back");
    run(&mut app, 0.1);
    assert_eq!(arm(&mut app), 0.0, "nor once the menu is closed, while it's held");
    key(&mut app, KeyCode::KeyQ, ButtonState::Released);
    run(&mut app, 0.05);
    tap(&mut app, KeyCode::KeyQ);
    assert_eq!(arm(&mut app), 4.5, "pressed again, Q switches the view");
    tap(&mut app, KeyCode::KeyV);
    assert_eq!(arm(&mut app), 4.5, "V no more");
    tap(&mut app, KeyCode::KeyQ);

    walk(&mut app, 0.3);
    assert!(position(&mut app, "Player").z.abs() < 0.01, "W no more");
    key(&mut app, KeyCode::ArrowUp, ButtonState::Pressed);
    run(&mut app, 0.3);
    key(&mut app, KeyCode::ArrowUp, ButtonState::Released);
    run(&mut app, 0.05);
    assert!(position(&mut app, "Player").z < -0.1, "Up walks ahead");

    // Open as play starts with a line waiting for its key (for a picture): the
    // other lines show the keys the player's class binds after the menu is made.
    let mut app = game_app((GamePlugin, WidgetPlugin));
    app.world_mut().spawn(monitor());
    app.world_mut().spawn((Window::default(), PrimaryWindow));
    app.world_mut().spawn(player_camera());
    spawn_object(app.world_mut(), &floor());
    let fields = [("start_open", "true"), ("start_rebinding", "\"JUMP\"")];
    let options = LevelObjectData::new("Screen Options", Transform::IDENTITY, ObjectKind::Empty)
        .with_actor(actor("ScreenOptions", &fields));
    spawn_object(app.world_mut(), &options);
    spawn_object(app.world_mut(), &player(Vec3::ZERO));
    run(&mut app, 0.1);
    assert_eq!(text_of(&mut app, "Key JUMP"), "PRESS A KEY");
    assert_eq!(text_of(&mut app, "Key FORWARD"), "W");
    tap(&mut app, KeyCode::KeyJ);
    assert_eq!(text_of(&mut app, "Key JUMP"), "J");
}

/// The keys chosen in CONTROLS are the player's: kept in their settings file and
/// played in the next run over the project's keys and over those a class binds
/// in its on_begin (the Inventory's I); DEFAULT KEYS puts the game's back, in
/// later runs too.
#[test]
fn apartment_options_menu_keeps_the_players_keys() {
    use bevy::window::PrimaryWindow;
    use nos_engine::{
        settings::{ScreenSettings, UserSettings, GAME_SETTINGS_FILE},
        widget::{WidgetEvent, WidgetPlugin, WidgetSays},
    };
    let file = settings_file("keys");
    let start = |file: &std::path::Path| {
        let mut app = game_app((GamePlugin, WidgetPlugin));
        app.insert_resource(UserSettings::new(ScreenSettings::default(), Some(file.to_path_buf())));
        app.world_mut().spawn(monitor());
        app.world_mut().spawn((Window::default(), PrimaryWindow));
        app.world_mut().spawn(player_camera());
        spawn_object(app.world_mut(), &floor());
        spawn_object(app.world_mut(), &player(Vec3::ZERO));
        let options = LevelObjectData::new("Screen Options", Transform::IDENTITY, ObjectKind::Empty)
            .with_actor(actor("ScreenOptions", &[("start_open", "true")]));
        spawn_object(app.world_mut(), &options);
        let inventory = LevelObjectData::new("Inventory", Transform::IDENTITY, ObjectKind::Empty).with_actor(actor("Inventory", &[]));
        spawn_object(app.world_mut(), &inventory);
        run(&mut app, 0.1);
        app
    };
    let click = |app: &mut App, name: &str| {
        let (button, _) = element(app, name).unwrap();
        let says = WidgetSays::Clicked;
        app.world_mut().send_event(WidgetEvent { widget: Entity::PLACEHOLDER, part: String::new(), says, element: Some(button) });
        run(app, 0.05);
    };
    let walk_up = |app: &mut App| {
        let before = position(app, "Player").z;
        key(app, KeyCode::ArrowUp, ButtonState::Pressed);
        run(app, 0.3);
        key(app, KeyCode::ArrowUp, ButtonState::Released);
        run(app, 0.05);
        position(app, "Player").z < before - 0.1
    };

    let mut app = start(&file);
    assert_eq!(text_of(&mut app, "Key INVENTORY"), "I", "the Inventory's own, bound in its on_begin");
    click(&mut app, "Rebind FORWARD");
    tap(&mut app, KeyCode::ArrowUp);
    click(&mut app, "Rebind INVENTORY");
    tap(&mut app, KeyCode::KeyK);
    assert_eq!((text_of(&mut app, "Key FORWARD"), text_of(&mut app, "Key INVENTORY")), ("UP".into(), "K".into()));
    let saved = std::fs::read_to_string(file.with_file_name(GAME_SETTINGS_FILE)).unwrap();
    assert!(saved.contains("\"Up\"") && saved.contains("\"OpenInventory\""), "saved at once: {saved}");

    // The next run plays them, over the project's W and the Inventory's I.
    let mut app = start(&file);
    assert_eq!(text_of(&mut app, "Key FORWARD"), "UP");
    assert_eq!(text_of(&mut app, "Key INVENTORY"), "K");
    assert_eq!(text_of(&mut app, "Key BACK"), "S", "the other lines as the game's");
    click(&mut app, "Back");
    run(&mut app, 0.1);
    assert!(walk_up(&mut app), "Up walks ahead");

    // DEFAULT KEYS: W and I again, in this run and the next.
    tap(&mut app, KeyCode::Tab);
    click(&mut app, "Default Keys");
    assert_eq!((text_of(&mut app, "Key FORWARD"), text_of(&mut app, "Key INVENTORY")), ("W".into(), "I".into()));
    let mut app = start(&file);
    assert_eq!((text_of(&mut app, "Key FORWARD"), text_of(&mut app, "Key INVENTORY")), ("W".into(), "I".into()));
    click(&mut app, "Back");
    run(&mut app, 0.1);
    assert!(!walk_up(&mut app), "Up no more");

    // BACK chosen as W, FORWARD's own key: W walks back, FORWARD has none left.
    tap(&mut app, KeyCode::Tab);
    click(&mut app, "Rebind BACK");
    tap(&mut app, KeyCode::KeyW);
    assert_eq!((text_of(&mut app, "Key BACK"), text_of(&mut app, "Key FORWARD")), ("W".into(), "-".into()));
    click(&mut app, "Back");
    run(&mut app, 0.1);
    let before = position(&mut app, "Player").z;
    walk(&mut app, 0.3);
    assert!(position(&mut app, "Player").z > before + 0.1, "W walks back");
    let _ = std::fs::remove_dir_all(file.parent().unwrap());
}

/// The options menu pauses the game: a crate hangs in the air while it's open,
/// and Shift let go of meanwhile doesn't leave the player running.
#[test]
fn apartment_options_menu_pauses_the_game() {
    use nos_engine::widget::{WidgetEvent, WidgetPlugin, WidgetSays};
    let mut app = game_app((GamePlugin, WidgetPlugin));
    app.world_mut().spawn(player_camera());
    spawn_object(app.world_mut(), &floor());
    spawn_object(app.world_mut(), &player(Vec3::ZERO));
    let mut falling = solid(Shape::Cuboid { size: [1.0; 3] }, Transform::from_xyz(5.0, 20.0, 0.0));
    falling.name = "Crate".into();
    falling.physics = Some(PhysicsProp::default());
    spawn_object(app.world_mut(), &falling);
    let options = LevelObjectData::new("Screen Options", Transform::IDENTITY, ObjectKind::Empty)
        .with_actor(actor("ScreenOptions", &[]));
    spawn_object(app.world_mut(), &options);
    run(&mut app, 0.3);
    let speed = |app: &mut App| app.world_mut().query::<&Character>().single(app.world()).unwrap().walk_speed;
    key(&mut app, KeyCode::ShiftLeft, ButtonState::Pressed);
    run(&mut app, 0.1);
    assert_eq!(speed(&mut app), 8.0, "running");

    tap(&mut app, KeyCode::Tab);
    let height = position(&mut app, "Crate").y;
    assert!(height < 19.8, "it was falling: {height}");
    key(&mut app, KeyCode::ShiftLeft, ButtonState::Released);
    run(&mut app, 1.0);
    assert_eq!(position(&mut app, "Crate").y, height);

    let (back, _) = element(&mut app, "Back").unwrap();
    let says = WidgetSays::Clicked;
    app.world_mut().send_event(WidgetEvent { widget: Entity::PLACEHOLDER, part: String::new(), says, element: Some(back) });
    run(&mut app, 0.3);
    assert!(position(&mut app, "Crate").y < height - 0.5, "falling on");
    assert_eq!(speed(&mut app), 4.0, "walking");
}

/// The options menu's CONTROLS with any key and the mouse: a key with no short
/// name (Delete, the number pad's, punctuation) is bound by its name; a click on
/// the menu cancels (the waiting line clicked again too) and isn't bound; a
/// click outside the menu binds the mouse button.
#[test]
fn apartment_options_menu_rebinds_any_key_and_the_mouse() {
    use bevy::{
        asset::RenderAssetUsages,
        input::mouse::MouseButtonInput,
        render::{
            camera::RenderTarget,
            render_resource::{Extent3d, TextureDimension, TextureFormat},
        },
        ui::ComputedNode,
        window::PrimaryWindow,
    };
    use nos_engine::{
        render::NosScreenCamera,
        widget::{PictureCursor, WidgetEvent, WidgetPart, WidgetPlugin, WidgetPointer, WidgetSays},
    };
    let mut app = game_app((GamePlugin, WidgetPlugin));
    app.world_mut().spawn(monitor());
    let window = app.world_mut().spawn((Window::default(), PrimaryWindow)).id();
    app.world_mut().spawn(player_camera());
    let size = Extent3d { width: 1280, height: 720, depth_or_array_layers: 1 };
    let picture = Image::new_fill(size, TextureDimension::D2, &[0; 4], TextureFormat::Bgra8UnormSrgb, RenderAssetUsages::default());
    let picture = app.world_mut().resource_mut::<Assets<Image>>().add(picture);
    let screen = app.world_mut().spawn((NosScreenCamera, Camera { target: RenderTarget::Image(picture.into()), order: 5, ..default() })).id();
    spawn_object(app.world_mut(), &floor());
    spawn_object(app.world_mut(), &player(Vec3::ZERO));
    let options = LevelObjectData::new("Screen Options", Transform::IDENTITY, ObjectKind::Empty)
        .with_actor(actor("ScreenOptions", &[]));
    spawn_object(app.world_mut(), &options);
    run(&mut app, 0.1);
    let clicked = |app: &mut App, name: &str| {
        let (button, _) = element(app, name).unwrap();
        let says = WidgetSays::Clicked;
        app.world_mut().send_event(WidgetEvent { widget: Entity::PLACEHOLDER, part: String::new(), says, element: Some(button) });
        run(app, 0.05);
    };
    // The mouse at a point of the screen, a button going down or up there.
    let mouse = |app: &mut App, at: Vec2, button: MouseButton, state: ButtonState| {
        app.world_mut().insert_resource(PictureCursor::At(Some(at)));
        let mut pointer = app.world_mut().resource_mut::<WidgetPointer>();
        (pointer.camera, pointer.position) = (Some(screen), Some(at));
        app.world_mut().send_event(MouseButtonInput { button, state, window });
        run(app, 0.05);
    };

    tap(&mut app, KeyCode::Tab);
    // CONTROLS drawn where layout would put it (it isn't run here): 400 to 800 across.
    let (panel, _) = element(&mut app, "Controls").unwrap();
    let mut parts = app.world_mut().query::<(Entity, &WidgetPart)>();
    let node = parts.iter(app.world()).find(|(_, p)| p.element == Some(panel)).map(|(e, _)| e).expect("drawn");
    let at = GlobalTransform::from_translation(Vec3::new(600.0, 360.0, 0.0));
    let laid_out = ComputedNode { size: Vec2::new(400.0, 600.0), ..ComputedNode::DEFAULT };
    app.world_mut().entity_mut(node).insert((laid_out, at, InheritedVisibility::VISIBLE));

    // Keys with no short name, by Bevy's.
    clicked(&mut app, "Rebind JUMP");
    tap(&mut app, KeyCode::Delete);
    assert_eq!(text_of(&mut app, "Key JUMP"), "DELETE");
    clicked(&mut app, "Rebind RUN");
    tap(&mut app, KeyCode::Numpad1);
    assert_eq!(text_of(&mut app, "Key RUN"), "NUMPAD1");
    clicked(&mut app, "Rebind VIEW");
    tap(&mut app, KeyCode::Comma);
    assert_eq!(text_of(&mut app, "Key VIEW"), "COMMA");

    // A click on the menu cancels: the line keeps its key, and its press isn't bound.
    clicked(&mut app, "Rebind JUMP");
    mouse(&mut app, Vec2::new(600.0, 200.0), MouseButton::Left, ButtonState::Pressed);
    assert_eq!(text_of(&mut app, "Key JUMP"), "DELETE", "cancelled");
    // Let go of on the waiting line itself: it doesn't wait again.
    mouse(&mut app, Vec2::new(600.0, 200.0), MouseButton::Left, ButtonState::Released);
    clicked(&mut app, "Rebind JUMP");
    assert_eq!(text_of(&mut app, "Key JUMP"), "DELETE", "clicked again: cancelled");
    // The next click on it waits again.
    mouse(&mut app, Vec2::new(600.0, 200.0), MouseButton::Left, ButtonState::Pressed);
    mouse(&mut app, Vec2::new(600.0, 200.0), MouseButton::Left, ButtonState::Released);
    clicked(&mut app, "Rebind JUMP");
    assert_eq!(text_of(&mut app, "Key JUMP"), "PRESS A KEY");
    // A click outside the menu is the mouse button chosen.
    mouse(&mut app, Vec2::new(1100.0, 600.0), MouseButton::Left, ButtonState::Pressed);
    assert_eq!(text_of(&mut app, "Key JUMP"), "MOUSELEFT");
    mouse(&mut app, Vec2::new(1100.0, 600.0), MouseButton::Left, ButtonState::Released);
    // Any other button, on the menu too (it doesn't work the menu).
    clicked(&mut app, "Rebind FORWARD");
    mouse(&mut app, Vec2::new(600.0, 200.0), MouseButton::Right, ButtonState::Pressed);
    assert_eq!(text_of(&mut app, "Key FORWARD"), "MOUSERIGHT");
    assert_eq!(text_of(&mut app, "Key BACK"), "S");
}

#[test]
fn cpp_field_info_reaches_details_as_cpp_says_it() {
    use nos_engine::actor::cpp::NosField;
    use std::mem::{offset_of, size_of};
    // NosField is laid out alike on both sides.
    let mut layout = [0_u32; 16];
    let count = unsafe { field_info_probe_layout(layout.as_mut_ptr()) } as usize;
    let rust = [
        size_of::<NosField>(),
        offset_of!(NosField, name),
        offset_of!(NosField, kind),
        offset_of!(NosField, object_class),
        offset_of!(NosField, data_kind),
        offset_of!(NosField, tooltip),
        offset_of!(NosField, units),
        offset_of!(NosField, asset),
        offset_of!(NosField, flags),
        offset_of!(NosField, clamp_min),
        offset_of!(NosField, clamp_max),
        offset_of!(NosField, edit_condition),
        offset_of!(NosField, display_name),
    ]
    .map(|n| n as u32);
    assert_eq!(&layout[..count], rust.as_slice());

    let mut app = test_app_with(60.0, GamePlugin);
    app.add_cpp_game(field_info_probe_test_classes);
    let registry = app.world().resource::<ActorRegistry>();
    let class = &registry.0["FieldInfoProbe"];
    let range = class.info("range");
    assert_eq!(range.tooltip, "How far it lights.");
    assert_eq!((range.units, range.clamp_min, range.clamp_max), (Some(Unit::Metres), Some(0.0), Some(20.0)));
    assert_eq!((range.condition(), range.edit_condition_hides), (Some(("lit", true)), false));
    let steps = class.info("steps");
    assert_eq!((steps.condition(), steps.edit_condition_hides), (Some(("lit", false)), true));
    assert_eq!(class.info("hum_sound").asset, Some(AssetKind::Sound));
    assert_eq!(class.info("pictures").asset, Some(AssetKind::Texture), "on an array's texts");
    assert_eq!(class.info("cutscene").asset, Some(AssetKind::Sequence), "a sequence's file (C API 77)");
    let delays = class.info("delays");
    assert_eq!((delays.units, delays.clamp_min, delays.clamp_max), (Some(Unit::Seconds), Some(0.1), None));
    assert_eq!(class.info("lit").tooltip, "On as play starts.");
    assert_eq!(*class.info("note"), FieldInfo::NONE);
    assert!(!class.info.contains_key("note"), "nothing said: not kept");
    // Its edit conditions, from the object's fields or the class's defaults.
    let mut probe = ActorData::new("FieldInfoProbe");
    assert!(!class.can_edit("range", &probe) && class.can_edit("steps", &probe));
    probe.set("lit", "true").unwrap();
    assert!(class.can_edit("range", &probe) && !class.can_edit("steps", &probe));

    // The Apartment's classes say what their sound fields are, instead of
    // Details guessing from "sound" in the name, and give their fields tooltips.
    for (class, field) in [("Door", "open_sound"), ("Keypad", "key_sound"), ("Hands", "pick_up_sound")] {
        assert_eq!(registry.0[class].info(field).asset, Some(AssetKind::Sound), "{class}.{field}");
    }
    let player = &registry.0["PlayerCharacter"];
    // Used whenever V switches to third person, not only when it starts so: no condition.
    assert_eq!(player.info("arm_length").condition(), None);
    assert_eq!(player.info("walk_speed").units, Some(Unit::MetresPerSecond));
    let options = &registry.0["ScreenOptions"];
    assert!(options.info("start_rebinding").edit_condition_hides);
    // Their tooltips are the /// comments above the fields in their headers,
    // read by the engine's header tool when building.
    assert_eq!(registry.0["Door"].info("angle").tooltip, "Degrees it opens.");
    assert_eq!(registry.0["Notice"].info("lines").tooltip, "A row each; an empty one for a gap.");
    // Names as Unreal shows them, or as the class says.
    assert_eq!(registry.0["Notice"].display_name("signed_by"), "Signed By");
    assert_eq!(registry.0["Door"].display_name("hinge"), "Hinge Offset");
    assert_eq!(registry.0["Door"].display_name("open_sound"), "Open Sound");
    let untold: Vec<_> = registry
        .0
        .iter()
        .filter(|(name, _)| !name.ends_with("Probe") && !["Nesting", "Mover", "Watcher"].contains(&name.as_str()))
        .flat_map(|(name, class)| class.defaults.iter().filter(|(f, _)| class.info(f).tooltip.is_empty()).map(move |(f, _)| format!("{name}.{f}")))
        .collect();
    assert!(untold.is_empty(), "fields of the Apartment without a tooltip: {untold:?}");
}

#[test]
fn cpp_tooltips_come_from_the_comments_in_the_headers() {
    let mut app = test_app_with(60.0, GamePlugin);
    app.add_cpp_game(comment_probe_test_classes);
    let class = &app.world().resource::<ActorRegistry>().0["CommentProbe"];
    let tooltip = |field: &str| class.info(field).tooltip.clone();
    assert_eq!(tooltip("range"), "Read from its comment, over two lines.");
    assert_eq!(tooltip("lit"), "Said in code.", "a tooltip given in code wins");
    assert_eq!(tooltip("start"), "Given to the field f.add names \"start\".", "found by its member");
    assert_eq!(tooltip("signed_by"), "", "a plain // comment is none");
    assert_eq!(tooltip("count"), "After it, on its line; shown as \"How Many\".");
    assert_eq!(tooltip("angle"), "In degrees: 90°.", "a /** */ block, and not ASCII");
    assert_eq!(class.display_name("count"), "How Many", "as f.add(...).display_name says");
    assert_eq!(class.display_name("signed_by"), "Signed By");
    // A class whose game didn't include the header has none (FieldInfoProbe's
    // .cpp doesn't), and the saved names stay as they are.
    let mut app = test_app_with(60.0, GamePlugin);
    app.add_cpp_game(field_info_probe_test_classes);
    let probe = &app.world().resource::<ActorRegistry>().0["FieldInfoProbe"];
    assert_eq!(probe.info("note").tooltip, "");
    let names: Vec<_> = class.defaults.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, ["angle", "count", "lit", "range", "signed_by", "start"]);
}

/// The import settings kept beside the Apartment's assets can be read, belong to a file
/// that's there and say something; its wind outside is unpacked as it plays; its neon
/// signs' buzz loops a part after its quieter start, and before it fades at its end.
#[test]
fn the_apartments_import_settings_are_good() {
    use nos_engine::import::{asset_of_settings, ImportSettings, LoopRegion, SoundDecoding, SoundImport};
    fn walk(folder: &std::path::Path, found: &mut Vec<std::path::PathBuf>) {
        for entry in std::fs::read_dir(folder).unwrap().flatten() {
            match entry.path().is_dir() {
                true => walk(&entry.path(), found),
                false => found.extend(asset_of_settings(&entry.path().to_string_lossy()).map(Into::into)),
            }
        }
    }
    let mut assets = Vec::new();
    walk(&asset_root(), &mut assets);
    for asset in &assets {
        assert!(asset.is_file(), "{} isn't there", asset.display());
        assert!(!ImportSettings::load(asset).unwrap_or_else(|why| panic!("{}: {why}", asset.display())).is_usual(), "{}", asset.display());
    }
    let wind = assets.iter().find(|asset| asset.ends_with("night_wind.wav")).expect("the wind's");
    assert_eq!(ImportSettings::load(wind), Ok(ImportSettings::Sound(SoundImport { decoding: SoundDecoding::WhilePlaying, ..Default::default() })));
    let buzz = assets.iter().find(|asset| asset.ends_with("neon_buzz.wav")).expect("the neon's");
    let Ok(ImportSettings::Sound(SoundImport { loop_region: Some(LoopRegion { start, end }), .. })) = ImportSettings::load(buzz) else { panic!("no loop region") };
    // (One channel of 16 bits at 44.1 kHz, after its 44 bytes of header.)
    let seconds = (std::fs::metadata(buzz).unwrap().len() - 44) as f64 / 2.0 / 44_100.0;
    assert!(start > 0.2 && end < seconds - 0.03, "{start} to {end} of {seconds} s");
}
