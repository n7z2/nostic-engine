//! The Apartment's items: taking them, looking at them, the Inventory and keys, through
//! the real C++ classes with the player's own keys and clicks.

use super::*;
use nos_engine::{
    input_actions::InputActions,
    player::{InputMode, PlayerInput},
    widget::{ModelView, WidgetEvent, WidgetPlugin, WidgetSays},
};

pub(super) const KEY: &str = "Items/Bedroom Key.data.ron";
pub(super) const TAPE: &str = "Items/Video Tape.data.ron";

fn inventory() -> LevelObjectData {
    LevelObjectData::new("Inventory", Transform::IDENTITY, ObjectKind::Empty).with_actor(actor("Inventory", &[]))
}

/// A small box 1.5 m ahead of the eyes that is the item of the file `item`; `nth` one
/// behind the other.
pub(super) fn thing(name: &str, item: &str, nth: usize) -> LevelObjectData {
    let at = Transform::from_xyz(0.0, 1.6, -1.2 - nth as f32 * 0.08);
    let mut thing = solid(Shape::Cuboid { size: [0.2, 0.2, 0.04] }, at);
    thing.name = name.into();
    thing.tags = vec!["Pickup".into()];
    thing.with_actor(actor("Pickup", &[("item", &format!("\"{item}\""))]))
}

/// A test app with widgets, and with what shows and hides a level's objects as play
/// starts and stops.
pub(super) fn items_app() -> App {
    let mut app = game_app((GamePlugin, WidgetPlugin, nos_engine::level::LevelPlugin));
    app.init_asset::<bevy::gltf::Gltf>();
    app.world_mut().spawn(player_camera());
    app
}

/// The player at the origin with Hands and an Inventory, looking at `objects`.
pub(super) fn play(objects: &[LevelObjectData]) -> App {
    put_in(items_app(), objects)
}

/// As [`play`], with the test's own item files (name, text) instead of the Apartment's.
fn play_with(files: &[(&str, &str)], objects: &[LevelObjectData]) -> App {
    static FOLDERS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let nth = FOLDERS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let folder = std::env::temp_dir().join(format!("nos_items_{}_{nth}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    for (name, text) in files {
        std::fs::write(folder.join(format!("{name}.data.ron")), text).unwrap();
    }
    let mut app = items_app();
    app.world_mut().resource_mut::<nos_engine::actor::DataAssets>().read_from(&folder);
    let app = put_in(app, objects);
    let _ = std::fs::remove_dir_all(folder);
    app
}

fn put_in(mut app: App, objects: &[LevelObjectData]) -> App {
    for object in [floor(), player(Vec3::ZERO), hands(), inventory()].iter().chain(objects) {
        spawn_object(app.world_mut(), object);
    }
    run(&mut app, 0.3);
    app
}

fn named(app: &mut App, name: &str) -> Entity {
    let mut query = app.world_mut().query_filtered::<(Entity, &Name), With<LevelObject>>();
    query.iter(app.world()).find(|(_, n)| n.as_str() == name).unwrap_or_else(|| panic!("no {name}")).0
}

/// Drawn, as far as the object itself says.
fn is_shown(app: &mut App, name: &str) -> bool {
    let object = named(app, name);
    !matches!(app.world().get::<Visibility>(object), Some(Visibility::Hidden))
}

fn screen(app: &mut App, name: &str) -> bool {
    element(app, name).expect("made by the Inventory").1.visible
}

/// (game paused, who has the mouse and keys, cursor shown): as in play, and as with a
/// screen open.
fn state(app: &mut App) -> (bool, InputMode, bool) {
    let input = app.world().resource::<PlayerInput>();
    let (mode, cursor) = (input.mode, input.show_mouse_cursor);
    (nos_engine::pause::is_paused(app.world()), mode, cursor)
}
const PLAYING: (bool, InputMode, bool) = (false, InputMode::Game, false);
const IN_A_SCREEN: (bool, InputMode, bool) = (true, InputMode::Widgets, true);

fn click(app: &mut App, name: &str) {
    let (button, _) = element(app, name).unwrap_or_else(|| panic!("no {name}"));
    app.world_mut().send_event(WidgetEvent {
        widget: Entity::PLACEHOLDER,
        part: String::new(),
        says: WidgetSays::Clicked,
        element: Some(button),
    });
    run(app, 0.05);
}

/// What a view shows: its model, if it's shown.
fn model_in(app: &mut App, view: &str) -> Option<String> {
    let (model, look) = element(app, &format!("{view} Model")).unwrap();
    look.visible.then(|| app.world().get::<ModelView>(model).map(|v| v.model.clone()).unwrap_or_default())
}

pub(super) fn look(app: &mut App, pitch: f32, yaw: f32) {
    let mut query = app.world_mut().query_filtered::<&mut Pawn, With<PlayerController>>();
    let mut pawn = query.single_mut(app.world_mut()).unwrap();
    (pawn.pitch, pawn.yaw) = (pitch, yaw);
    run(app, 0.1);
}

/// Takes what's looked at: E to look at it, E to take it.
pub(super) fn take(app: &mut App) {
    tap(app, KeyCode::KeyE);
    assert!(screen(app, "Look"), "looked at first");
    tap(app, KeyCode::KeyE);
    assert!(!screen(app, "Look"));
}

#[test]
fn a_kept_item_is_looked_at_then_put_back_or_taken() {
    let mut app = play(&[thing("Key", KEY, 0)]);
    assert_eq!(prompt(&mut app), "[E] Take Bedroom Key", "its name from the data file");
    tap(&mut app, KeyCode::KeyE);
    assert!(screen(&mut app, "Look") && !screen(&mut app, "Kept"));
    assert_eq!(state(&mut app), IN_A_SCREEN);
    assert_eq!(model_in(&mut app, "Looked At").as_deref(), Some("Items/bedroom_key.glb"));
    assert_eq!(text_of(&mut app, "Looked At Name"), "Bedroom Key");
    assert!(text_of(&mut app, "Looked At Words").contains("worn plastic tag"));
    assert_eq!(text_of(&mut app, "Take Text"), "[E] TAKE");
    assert_eq!(text_of(&mut app, "Put Back Text"), "[R] PUT BACK");
    assert!(!is_shown(&mut app, "Key"), "it's here, not there");
    assert!(!element(&mut app, "Hands").unwrap().1.visible, "no prompt over it");

    // The player neither walks nor looks meanwhile.
    key(&mut app, KeyCode::KeyW, ButtonState::Pressed);
    app.world_mut().send_event(bevy::input::mouse::MouseMotion { delta: Vec2::new(200.0, 50.0) });
    run(&mut app, 0.4);
    key(&mut app, KeyCode::KeyW, ButtonState::Released);
    assert!(position(&mut app, "Player").length() < 0.01);
    let mut pawns = app.world_mut().query_filtered::<&Pawn, With<PlayerController>>();
    assert_eq!(pawns.single(app.world()).unwrap().yaw, 0.0);

    // Esc puts it back as it was.
    tap(&mut app, KeyCode::Escape);
    assert_eq!(state(&mut app), PLAYING);
    assert!(is_shown(&mut app, "Key") && !screen(&mut app, "Look"));
    assert_eq!(prompt(&mut app), "[E] Take Bedroom Key");
    assert!(element(&mut app, "Hands").unwrap().1.visible);

    // So does its button; TAKE takes it.
    tap(&mut app, KeyCode::KeyE);
    click(&mut app, "Put Back");
    assert!(is_shown(&mut app, "Key") && state(&mut app) == PLAYING);
    tap(&mut app, KeyCode::KeyE);
    click(&mut app, "Take");
    assert_eq!(state(&mut app), PLAYING);
    run(&mut app, 0.2);
    assert!(!is_shown(&mut app, "Key"));
    assert_eq!(prompt(&mut app), "", "not there to be looked at any more");

    stop(&mut app);
    assert!(is_shown(&mut app, "Key"));
    assert_eq!(position(&mut app, "Key"), Vec3::new(0.0, 1.6, -1.2));
}

#[test]
fn the_tape_is_carried_as_before_and_can_be_looked_at() {
    let mut app = play(&[thing("Tape", TAPE, 0)]);
    assert_eq!(prompt(&mut app), "[E] Pick up Video Tape");
    tap(&mut app, KeyCode::KeyE);
    run(&mut app, 0.1);
    assert!(!screen(&mut app, "Look"), "into the hands at once");
    assert!(world_position(&mut app, "Tape").distance(Vec3::new(0.0, 1.4, -0.55)) < 0.15);
    assert_eq!(text_of(&mut app, "Look Prompt"), "[R] Look at");

    tap(&mut app, KeyCode::KeyR);
    assert!(screen(&mut app, "Look") && !is_shown(&mut app, "Tape"));
    assert!(element(&mut app, "Take").is_none(), "it isn't kept");
    assert_eq!(text_of(&mut app, "Put Back Text"), "[R] BACK");
    tap(&mut app, KeyCode::KeyR);
    assert!(is_shown(&mut app, "Tape") && state(&mut app) == PLAYING);

    look(&mut app, -1.0, 0.0);
    assert_eq!(prompt(&mut app), "[E] Put down", "still in the hands");
    tap(&mut app, KeyCode::KeyE);
    run(&mut app, 0.1);
    assert!(position(&mut app, "Tape").y < 0.2, "on the floor");
    assert_eq!(text_of(&mut app, "Look Prompt"), "");
    tap(&mut app, KeyCode::KeyI);
    assert_eq!(text_of(&mut app, "Kept Message"), "YOU HAVE NOTHING WITH YOU");
}

/// A small thing needn't be hit exactly, but not from far beside it or through a wall.
#[test]
fn a_small_item_is_taken_by_aiming_close_beside_it() {
    let beside = |gap: f32, behind: bool| {
        let mut board = solid(Shape::Cuboid { size: [1.0, 1.0, 0.02] }, Transform::from_xyz(0.0, 1.6, -1.2));
        board.name = "Board".into();
        let mut small = thing("Key", KEY, 0);
        small.kind = solid(Shape::Cuboid { size: [0.04, 0.04, 0.02] }, Transform::IDENTITY).kind;
        small.transform = (&Transform::from_xyz(0.02 + gap, 1.6, if behind { -1.225 } else { -1.175 })).into();
        prompt(&mut play(&[board, small]))
    };
    assert_eq!(beside(0.03, false), "[E] Take Bedroom Key");
    assert_eq!(beside(0.09, false), "", "too far beside it");
    assert_eq!(beside(0.03, true), "", "behind the board");
}

#[test]
fn things_without_an_item_or_a_model_still_work() {
    // No class, a class without an item, and a file that isn't there: only carried.
    let mut plain = thing("Plain", "", 0);
    plain.actor = None;
    for object in [plain, thing("No Item", "", 0), thing("Gone", "Items/Not There.data.ron", 0)] {
        let name = object.name.clone();
        let mut app = play(&[object]);
        assert_eq!(prompt(&mut app), "[E] Pick up", "{name}");
        tap(&mut app, KeyCode::KeyE);
        tap(&mut app, KeyCode::KeyR);
        assert!(!screen(&mut app, "Look") && state(&mut app) == PLAYING, "{name}: nothing to look at");
        look(&mut app, -1.0, 0.0);
        assert_eq!(prompt(&mut app), "[E] Put down", "{name}");
    }

    // An item whose model is missing, and one with neither model nor picture.
    let files = [
        ("Broken", r#"(kind: "Item", fields: {"name": "Broken", "kept": true, "model": "Items/not_there.glb"})"#),
        ("Bare", r#"(kind: "Item", fields: {"name": "Bare", "kept": true})"#),
        ("Photo", r#"(kind: "Item", fields: {"name": "Photo", "kept": true, "picture": "Textures/Living Room/vhs_tape.png"})"#),
    ];
    let things = files.iter().enumerate().map(|(i, (name, _))| thing(name, &format!("{name}.data.ron"), i));
    let mut app = play_with(&files, &things.collect::<Vec<_>>());
    for (name, _) in files {
        assert_eq!(prompt(&mut app), format!("[E] Take {name}"));
        tap(&mut app, KeyCode::KeyE);
        assert_eq!(text_of(&mut app, "Looked At Name"), name);
        let shown = ["Model", "Picture"].map(|part| element(&mut app, &format!("Looked At {part}")).unwrap().1.visible);
        assert_eq!(shown, [name == "Broken", name == "Photo"], "{name}");
        tap(&mut app, KeyCode::KeyE);
        run(&mut app, 0.1);
    }
    tap(&mut app, KeyCode::KeyI);
    assert_eq!(text_of(&mut app, "Chosen Name"), "Photo");
    stop(&mut app);
}

/// The squares with the chosen one's edge.
fn chosen(app: &mut App) -> Vec<usize> {
    let edge = |app: &mut App, i: usize| format!("{:?}", element(app, &format!("Slot {i}")).unwrap().1).replace(&format!("Slot {i}"), "");
    let empty = edge(app, 9);
    (1..=9).filter(|i| edge(app, *i) != empty).collect()
}

#[test]
fn the_inventory_is_chosen_from_looked_at_and_put_down() {
    let names = ["Key 1", "Key 2", "Key 3", "Key 4"];
    let things: Vec<_> = names.iter().enumerate().map(|(i, name)| thing(name, KEY, i)).collect();
    let mut app = play(&things);
    tap(&mut app, KeyCode::KeyI);
    assert_eq!(state(&mut app), IN_A_SCREEN);
    assert_eq!(text_of(&mut app, "Kept Message"), "YOU HAVE NOTHING WITH YOU");
    for button in ["Look At Chosen", "Put Down Chosen"] {
        assert!(element(&mut app, button).is_none(), "nothing to do with nothing");
    }
    tap(&mut app, KeyCode::KeyI);
    assert_eq!(state(&mut app), PLAYING, "the same key closes it");

    // The same item four times: four things.
    for _ in names {
        take(&mut app);
        run(&mut app, 0.1);
    }
    tap(&mut app, KeyCode::KeyI);
    assert_eq!(model_in(&mut app, "Slot 4 Thing").as_deref(), Some("Items/bedroom_key.glb"));
    assert_eq!(model_in(&mut app, "Slot 5 Thing"), None);
    assert!(!element(&mut app, "Pages").unwrap().1.visible);
    // Only the chosen one, the last taken, turns.
    let spinning = |app: &mut App| {
        let mut query = app.world_mut().query::<&ModelView>();
        query.iter(app.world()).filter(|v| v.spin != 0.0).count()
    };
    assert_eq!(spinning(&mut app), 1);
    assert_eq!(chosen(&mut app), [4]);
    // Keys: the arrows and the ones the player walks with, and no further than there are.
    tap(&mut app, KeyCode::ArrowUp);
    assert_eq!(chosen(&mut app), [1]);
    tap(&mut app, KeyCode::ArrowLeft);
    tap(&mut app, KeyCode::KeyD);
    tap(&mut app, KeyCode::ArrowRight);
    assert_eq!(chosen(&mut app), [3]);
    tap(&mut app, KeyCode::KeyS);
    tap(&mut app, KeyCode::ArrowDown);
    tap(&mut app, KeyCode::ArrowRight);
    assert_eq!(chosen(&mut app), [4], "down to the last one");
    // The mouse: a click chooses, another looks at it.
    click(&mut app, "Slot 7");
    assert_eq!(chosen(&mut app), [4], "nothing there");
    click(&mut app, "Slot 2");
    assert_eq!(chosen(&mut app), [2]);
    click(&mut app, "Slot 2");
    assert!(screen(&mut app, "Look") && !screen(&mut app, "Kept"));
    assert!(element(&mut app, "Take").is_none(), "it's taken already");
    assert_eq!(state(&mut app), IN_A_SCREEN);
    tap(&mut app, KeyCode::KeyR);
    assert!(screen(&mut app, "Kept") && !screen(&mut app, "Look"), "back to the inventory");
    assert_eq!((chosen(&mut app), state(&mut app)), (vec![2], IN_A_SCREEN));
    assert!(!is_shown(&mut app, "Key 2"), "still with the player");

    // Put down on the floor in front; the others stay.
    tap(&mut app, KeyCode::KeyG);
    assert_eq!(state(&mut app), PLAYING);
    run(&mut app, 0.3);
    let down = position(&mut app, "Key 2");
    assert!((down.y - 0.12).abs() < 0.02 && (-1.0..-0.4).contains(&down.z), "on the floor: {down}");
    assert!(is_shown(&mut app, "Key 2") && !is_shown(&mut app, "Key 1"));
    look(&mut app, -1.05, 0.0);
    assert_eq!(prompt(&mut app), "[E] Take Bedroom Key", "there to be taken again");
    tap(&mut app, KeyCode::KeyI);
    assert_eq!(model_in(&mut app, "Slot 4 Thing"), None, "three left");

    stop(&mut app);
    for (i, name) in names.iter().enumerate() {
        assert!(is_shown(&mut app, name) && position(&mut app, name).distance(Vec3::new(0.0, 1.6, -1.2 - i as f32 * 0.08)) < 1e-4);
    }
}

#[test]
fn more_than_fit_go_to_the_next_page() {
    let things: Vec<_> = (0..11).map(|i| thing(&format!("Key {i}"), KEY, i % 12)).collect();
    let mut app = play(&things);
    // All within reach, one behind the other.
    for _ in 0..11 {
        take(&mut app);
        run(&mut app, 0.1);
    }
    tap(&mut app, KeyCode::KeyI);
    assert_eq!(text_of(&mut app, "Page"), "2 / 2", "where the last one is");
    assert!(model_in(&mut app, "Slot 2 Thing").is_some() && model_in(&mut app, "Slot 3 Thing").is_none());
    click(&mut app, "Page After");
    assert_eq!(text_of(&mut app, "Page"), "2 / 2", "no further");
    click(&mut app, "Page Before");
    assert_eq!(text_of(&mut app, "Page"), "1 / 2");
    assert!(model_in(&mut app, "Slot 9 Thing").is_some());
    for _ in 0..3 {
        tap(&mut app, KeyCode::ArrowDown);
    }
    assert_eq!(text_of(&mut app, "Page"), "2 / 2", "down goes on to the next page");
    tap(&mut app, KeyCode::KeyG);
    tap(&mut app, KeyCode::KeyI);
    tap(&mut app, KeyCode::KeyG);
    tap(&mut app, KeyCode::KeyI);
    assert!(!element(&mut app, "Pages").unwrap().1.visible, "nine fit on one");
}

#[test]
fn put_down_where_theres_nothing_under_it_falls_and_where_theres_no_room_stays() {
    // A key with physics stands still in the air until it's taken.
    let mut hanging = thing("Key", KEY, 0);
    hanging.physics = Some(PhysicsProp::default());
    // On the edge of a platform 3 m up.
    let mut platform = solid(Shape::Cuboid { size: [2.0, 3.0, 2.0] }, Transform::from_xyz(0.0, -1.5, 0.7));
    platform.name = "Platform".into();
    let mut app = items_app();
    let mut ground = floor();
    ground.transform = (&Transform::from_xyz(0.0, -3.0, 0.0)).into();
    for object in [ground, platform, player(Vec3::ZERO), hands(), inventory(), hanging] {
        spawn_object(app.world_mut(), &object);
    }
    run(&mut app, 0.5);
    assert!(position(&mut app, "Key").distance(Vec3::new(0.0, 1.6, -1.2)) < 0.001, "still until it's taken");
    take(&mut app);
    run(&mut app, 0.5);
    tap(&mut app, KeyCode::KeyI);
    tap(&mut app, KeyCode::KeyG);
    run(&mut app, 0.1);
    let falling = position(&mut app, "Key").y;
    run(&mut app, 1.5);
    let down = position(&mut app, "Key").y;
    assert!(falling > 0.5 && (-3.0..-2.7).contains(&down), "let go of and fell: {falling} {down}");

    // Walled in all round: it stays with the player, and the screen says why.
    let mut app = play(&[thing("Key", KEY, 0)]);
    take(&mut app);
    let mut wall = solid(Shape::Cuboid { size: [2.0, 3.0, 0.1] }, Transform::from_xyz(0.0, 1.5, -0.4));
    wall.name = "Wall".into();
    spawn_object(app.world_mut(), &wall);
    run(&mut app, 0.2);
    tap(&mut app, KeyCode::KeyI);
    tap(&mut app, KeyCode::KeyG);
    assert_eq!(text_of(&mut app, "Kept Message"), "NO ROOM TO PUT IT DOWN HERE");
    assert!(screen(&mut app, "Kept") && !is_shown(&mut app, "Key"));
    assert!(model_in(&mut app, "Slot 1 Thing").is_some());
}

#[test]
fn a_locked_door_wants_its_key_and_stays_unlocked() {
    let locked = || door(&[("locked", "true"), ("key", &format!("\"{KEY}\""))]);
    let mut app = play(&[locked()]);
    let shut = position(&mut app, "Door");
    assert_eq!(prompt(&mut app), "[E] Open", "nobody knows yet");
    tap(&mut app, KeyCode::KeyE);
    run(&mut app, 0.6);
    assert_eq!(position(&mut app, "Door"), shut);
    assert_eq!(prompt(&mut app), "Locked");

    // With its key it unlocks and opens at once.
    let mut app = play(&[locked(), thing("Key", KEY, 0)]);
    take(&mut app);
    run(&mut app, 0.1);
    assert_eq!(prompt(&mut app), "[E] Open");
    tap(&mut app, KeyCode::KeyE);
    run(&mut app, 1.0);
    assert!(position(&mut app, "Door").distance(shut) > 0.4);

    // Tried first, it then says which key it takes; another item doesn't help.
    let mut beside = thing("Key", KEY, 0);
    beside.transform = (&Transform::from_xyz(1.2, 1.6, 0.0).with_rotation(Quat::from_rotation_y(-std::f32::consts::FRAC_PI_2))).into();
    let mut app = play(&[locked(), beside]);
    tap(&mut app, KeyCode::KeyE);
    run(&mut app, 0.1);
    assert_eq!(prompt(&mut app), "Locked");
    look(&mut app, 0.0, -std::f32::consts::FRAC_PI_2);
    take(&mut app);
    look(&mut app, 0.0, 0.0);
    assert_eq!(prompt(&mut app), "[E] Unlock with Bedroom Key");
    tap(&mut app, KeyCode::KeyE);
    run(&mut app, 1.0);
    assert!(position(&mut app, "Door").distance(shut) > 0.4);

    // Another item of the inventory doesn't help.
    let files = [
        ("Right", r#"(kind: "Item", fields: {"name": "Right Key", "kept": true})"#),
        ("Other", r#"(kind: "Item", fields: {"name": "Other Key", "kept": true})"#),
    ];
    let wants_right = door(&[("locked", "true"), ("key", "\"Right.data.ron\"")]);
    let mut app = play_with(&files, &[wants_right, thing("Other", "Other.data.ron", 0), thing("Right", "Right.data.ron", 1)]);
    assert_eq!(prompt(&mut app), "[E] Take Other Key");
    take(&mut app);
    let right = named(&mut app, "Right");
    app.world_mut().get_mut::<Transform>(right).unwrap().translation = Vec3::new(1.2, 1.6, 0.0);
    run(&mut app, 0.1);
    tap(&mut app, KeyCode::KeyE);
    run(&mut app, 0.6);
    assert_eq!((position(&mut app, "Door"), prompt(&mut app).as_str()), (shut, "Locked"));
    look(&mut app, 0.0, -std::f32::consts::FRAC_PI_2);
    take(&mut app);
    look(&mut app, 0.0, 0.0);
    assert_eq!(prompt(&mut app), "[E] Unlock with Right Key", "with both");

    // A door that takes no key isn't opened by having one.
    let mut app = play(&[door(&[("locked", "true")]), thing("Key", KEY, 0)]);
    take(&mut app);
    run(&mut app, 0.1);
    tap(&mut app, KeyCode::KeyE);
    run(&mut app, 0.6);
    assert_eq!(position(&mut app, "Door"), shut);
    assert_eq!(prompt(&mut app), "Locked");
}

/// Sends `event` to the Door each time the player is in it, `x` metres to the side.
fn telling_zone(event: &str, x: f32) -> LevelObjectData {
    LevelObjectData::new(event, Transform::from_xyz(x, 1.0, 0.0), ObjectKind::Empty)
        .with_actor(actor("EventZone", &[("tell", &format!(r#"[{{"object": "Door", "event": "{event}"}}]"#)), ("once", "false")]))
        .with_volume(zone_volume())
}

/// The player goes to `x` and back, and the door has time to swing.
fn visit(app: &mut App, x: f32) {
    for x in [x, 0.0] {
        let player = named(app, "Player");
        app.world_mut().get_mut::<Transform>(player).unwrap().translation = Vec3::X * x;
        run(app, 0.6);
    }
}

#[test]
fn a_door_stays_unlocked_without_its_key_and_events_still_lock_it() {
    let locked = door(&[("locked", "true"), ("key", &format!("\"{KEY}\""))]);
    let (close, lock, unlock) = (8.0, 12.0, 16.0);
    let zones = [telling_zone("close", close), telling_zone("lock", lock), telling_zone("unlock", unlock)];
    let mut app = play(&[&[locked, thing("Key", KEY, 0)][..], &zones].concat());
    let shut = position(&mut app, "Door");
    take(&mut app);
    run(&mut app, 0.1);
    tap(&mut app, KeyCode::KeyE);
    run(&mut app, 1.0);
    assert!(position(&mut app, "Door").distance(shut) > 0.4);
    visit(&mut app, close);
    assert!(position(&mut app, "Door").distance(shut) < 0.01);
    // The key put down: the door opens without it.
    look(&mut app, 0.0, std::f32::consts::PI);
    tap(&mut app, KeyCode::KeyI);
    tap(&mut app, KeyCode::KeyG);
    look(&mut app, 0.0, 0.0);
    tap(&mut app, KeyCode::KeyE);
    run(&mut app, 1.0);
    assert!(position(&mut app, "Door").distance(shut) > 0.4, "stays unlocked");
    visit(&mut app, close);
    visit(&mut app, lock);
    tap(&mut app, KeyCode::KeyE);
    run(&mut app, 0.6);
    assert_eq!(prompt(&mut app), "Locked");
    assert!(position(&mut app, "Door").distance(shut) < 0.01);
    visit(&mut app, unlock);
    assert_eq!(prompt(&mut app), "[E] Open", "an event unlocks it as the keypad does");
}

/// Never two screens at once: the options menu, looking and the inventory each open only
/// when none has the game paused, and leave the mouse, keys and pause as they were.
#[test]
fn only_one_screen_is_open_at_a_time() {
    let options =
        LevelObjectData::new("Screen Options", Transform::IDENTITY, ObjectKind::Empty).with_actor(actor("ScreenOptions", &[]));
    let mut app = play(&[options, thing("Key", KEY, 0)]);
    // Options open: neither I nor E opens anything; after it the game goes on.
    tap(&mut app, KeyCode::Tab);
    assert!(screen(&mut app, "Options"));
    tap(&mut app, KeyCode::KeyI);
    tap(&mut app, KeyCode::KeyE);
    assert!(!screen(&mut app, "Kept") && !screen(&mut app, "Look"));
    assert!(!element(&mut app, "Hands").unwrap().1.visible);
    click(&mut app, "Back");
    assert_eq!(state(&mut app), PLAYING);

    // The inventory or looking open: Tab does nothing.
    for (open, name) in [(KeyCode::KeyI, "Kept"), (KeyCode::KeyE, "Look")] {
        tap(&mut app, open);
        tap(&mut app, KeyCode::Tab);
        assert!(screen(&mut app, name) && !screen(&mut app, "Options"));
        assert_eq!(state(&mut app), IN_A_SCREEN);
        tap(&mut app, KeyCode::Escape);
        run(&mut app, 0.1);
        assert_eq!(state(&mut app), PLAYING, "{name}");
        assert!(!screen(&mut app, "Options"), "Tab isn't kept for later");
    }

    // Both keys in the same frame, and E with Tab (its "look" comes a frame later): one.
    for together in [[KeyCode::Tab, KeyCode::KeyI], [KeyCode::KeyE, KeyCode::Tab], [KeyCode::KeyE, KeyCode::KeyI]] {
        for code in together {
            key(&mut app, code, ButtonState::Pressed);
        }
        run(&mut app, 0.1);
        let open = ["Options", "Kept", "Look"].map(|name| screen(&mut app, name));
        assert_eq!(open.iter().filter(|open| **open).count(), 1, "{together:?}: {open:?}");
        assert_eq!(state(&mut app), IN_A_SCREEN);
        for code in together {
            key(&mut app, code, ButtonState::Released);
        }
        run(&mut app, 0.05);
        if open[0] { click(&mut app, "Back") } else { tap(&mut app, KeyCode::Escape) }
        run(&mut app, 0.1);
        assert_eq!(state(&mut app), PLAYING, "{together:?}");
        assert!(is_shown(&mut app, "Key"));
    }
}

fn mouse_button(app: &mut App, button: MouseButton, state: ButtonState) {
    let window = Entity::PLACEHOLDER;
    app.world_mut().send_event(bevy::input::mouse::MouseButtonInput { button, state, window });
    run(app, 0.05);
}

/// A whole click on `name`: a widget says so once the button's let go of.
fn mouse_click(app: &mut App, name: &str) {
    mouse_button(app, MouseButton::Left, ButtonState::Pressed);
    mouse_button(app, MouseButton::Left, ButtonState::Released);
    if element(app, name).is_some() {
        click(app, name);
    }
}

/// The options menu lets any action be the left mouse button. On a screen the button is
/// the screen's: it turns the model and clicks what's under it.
#[test]
fn the_left_mouse_button_as_a_key_is_only_the_mouse_on_a_screen() {
    for action in ["Use", "LookAt", "OpenInventory", "PutDown"] {
        let mut app = play(&[thing("Key 1", KEY, 0), thing("Key 2", KEY, 1)]);
        let (context, was) = match action {
            "Use" => ("Hands", KeyCode::KeyE),
            "LookAt" => ("Inventory", KeyCode::KeyR),
            "OpenInventory" => ("Inventory", KeyCode::KeyI),
            _ => ("Inventory", KeyCode::KeyG),
        };
        let mut actions = app.world_mut().resource_mut::<InputActions>();
        actions.bind_key(context, action, MouseButton::Left, Vec3::X);
        actions.unbind_key(context, action, was);
        let look_at = |app: &mut App| {
            if action == "Use" {
                mouse_button(app, MouseButton::Left, ButtonState::Pressed);
                mouse_button(app, MouseButton::Left, ButtonState::Released);
            } else {
                tap(app, KeyCode::KeyE);
            }
            assert!(screen(app, "Look"), "{action}");
        };
        look_at(&mut app);
        // Down on the model, to turn it.
        mouse_button(&mut app, MouseButton::Left, ButtonState::Pressed);
        assert!(screen(&mut app, "Look"), "{action}: pressed to drag");
        mouse_button(&mut app, MouseButton::Left, ButtonState::Released);
        assert_eq!(text_of(&mut app, "Take Text"), if action == "Use" { "TAKE" } else { "[E] TAKE" });
        assert_eq!(text_of(&mut app, "Put Back Text"), if action == "LookAt" { "PUT BACK" } else { "[R] PUT BACK" });
        mouse_click(&mut app, "Put Back");
        assert!(is_shown(&mut app, "Key 1") && state(&mut app) == PLAYING, "{action}: put back, not taken");

        for _ in 0..2 {
            look_at(&mut app);
            mouse_click(&mut app, "Take");
            run(&mut app, 0.1);
        }
        let opens = action == "OpenInventory";
        if opens {
            mouse_button(&mut app, MouseButton::Left, ButtonState::Pressed);
            mouse_button(&mut app, MouseButton::Left, ButtonState::Released);
        } else {
            tap(&mut app, KeyCode::KeyI);
        }
        assert_eq!(chosen(&mut app), [2]);
        // Another square: chosen, and the one chosen before not looked at, put down or left.
        mouse_click(&mut app, "Slot 1");
        assert!(screen(&mut app, "Kept") && !screen(&mut app, "Look"), "{action}: only chosen");
        assert_eq!(chosen(&mut app), [1]);
        assert!(!is_shown(&mut app, "Key 1") && !is_shown(&mut app, "Key 2"));
        assert_eq!(text_of(&mut app, "Close Inventory Text"), if opens { "CLOSE" } else { "[I] CLOSE" });
        mouse_click(&mut app, "Look At Chosen");
        assert!(screen(&mut app, "Look"), "{action}");
    }
    // Another button is a key like any other.
    let mut app = play(&[thing("Key", KEY, 0)]);
    app.world_mut().resource_mut::<InputActions>().bind_key("Inventory", "LookAt", MouseButton::Right, Vec3::X);
    tap(&mut app, KeyCode::KeyE);
    mouse_button(&mut app, MouseButton::Right, ButtonState::Pressed);
    assert!(is_shown(&mut app, "Key") && state(&mut app) == PLAYING);
}

/// As the options menu changes them: the new keys do it and are the ones shown.
#[test]
fn changed_keys_are_used_and_shown() {
    let mut app = play(&[thing("Key", KEY, 0)]);
    let mut actions = app.world_mut().resource_mut::<InputActions>();
    for (action, was, now) in [("OpenInventory", KeyCode::KeyI, KeyCode::KeyJ), ("LookAt", KeyCode::KeyR, KeyCode::KeyL)] {
        actions.bind_key("Inventory", action, now, Vec3::X);
        actions.unbind_key("Inventory", action, was);
    }
    tap(&mut app, KeyCode::KeyI);
    assert!(!screen(&mut app, "Kept"));
    tap(&mut app, KeyCode::KeyJ);
    assert!(screen(&mut app, "Kept"));
    assert_eq!(text_of(&mut app, "Close Inventory Text"), "[J] CLOSE");
    tap(&mut app, KeyCode::KeyJ);
    tap(&mut app, KeyCode::KeyE);
    assert_eq!(text_of(&mut app, "Put Back Text"), "[L] PUT BACK");
    tap(&mut app, KeyCode::KeyL);
    assert_eq!(state(&mut app), PLAYING);
}

#[test]
fn stop_in_the_middle_leaves_nothing_behind() {
    for while_open in ["Look", "Kept"] {
        let mut app = play(&[thing("Key", KEY, 0), thing("Other", KEY, 1)]);
        if while_open == "Kept" {
            take(&mut app);
            run(&mut app, 0.1);
            tap(&mut app, KeyCode::KeyI);
        } else {
            tap(&mut app, KeyCode::KeyE);
        }
        assert!(screen(&mut app, while_open));
        stop(&mut app);
        app.update();
        assert!(is_shown(&mut app, "Key") && is_shown(&mut app, "Other"));
        assert_eq!(state(&mut app), PLAYING, "{while_open}");
        assert!(element(&mut app, "Kept").is_none(), "its widgets are gone");
        let actions = app.world().resource::<InputActions>();
        assert!(actions.keys_for_action("OpenInventory").is_empty(), "its keys are forgotten");
        // Solid again: a ray of the next play finds it.
        app.world_mut().resource_mut::<NextState<nos_engine::EngineMode>>().set(nos_engine::EngineMode::Playing);
        run(&mut app, 0.3);
        assert_eq!(prompt(&mut app), "[E] Take Bedroom Key");
        tap(&mut app, KeyCode::KeyI);
        assert_eq!(text_of(&mut app, "Kept Message"), "YOU HAVE NOTHING WITH YOU", "nothing kept from the last play");
    }
}

/// The Apartment as saved, with the player at `at`, turned by `yaw`. The models can't be
/// read here: the key is a box of its size, where it lies.
fn the_apartment(at: Vec3, yaw: f32) -> App {
    let mut level = Level::load(&level_path("Apartment")).unwrap();
    for object in &mut level.objects {
        match object.name.as_str() {
            "Player" => object.transform = (&Transform::from_translation(at).with_rotation(Quat::from_rotation_y(yaw))).into(),
            "Bedroom Key" => object.kind = solid(Shape::Cuboid { size: [0.16, 0.035, 0.005] }, Transform::IDENTITY).kind,
            _ => {}
        }
    }
    let mut app = items_app();
    app.init_resource::<nos_engine::bake::BakeCountdown>();
    nos_engine::level::replace_level(app.world_mut(), &level);
    run(&mut app, 11.0); // models that can't load are given up on after 10 s
    app
}

const AT_THE_BEDROOM_DOOR: Vec3 = Vec3::new(-0.5, 0.0, 4.0);

/// The key taken from the kitchen's counter opens the bedroom door.
#[test]
fn the_apartments_key_opens_the_bedroom() {
    let mut app = the_apartment(Vec3::new(-2.75, 0.0, -3.6), 0.0);
    let shut = position(&mut app, "Bedroom Door");
    let eyes = Vec3::new(-2.75, 1.6, -3.6);
    let to_key = position(&mut app, "Bedroom Key") - eyes;
    look(&mut app, (to_key.y / Vec2::new(to_key.x, to_key.z).length()).atan(), 0.0);
    assert_eq!(prompt(&mut app), "[E] Take Bedroom Key");
    take(&mut app);

    let player = named(&mut app, "Player");
    app.world_mut().get_mut::<Transform>(player).unwrap().translation = AT_THE_BEDROOM_DOOR;
    look(&mut app, 0.0, -std::f32::consts::FRAC_PI_2);
    run(&mut app, 0.2);
    assert_eq!(prompt(&mut app), "[E] Open");
    tap(&mut app, KeyCode::KeyE);
    run(&mut app, 1.0);
    assert!(position(&mut app, "Bedroom Door").distance(shut) > 0.4);
}

/// So does its code at the keypad, without the key.
#[test]
fn the_apartments_keypad_opens_the_bedroom() {
    let mut app = the_apartment(AT_THE_BEDROOM_DOOR, -std::f32::consts::FRAC_PI_2);
    let shut = position(&mut app, "Bedroom Door");
    tap(&mut app, KeyCode::KeyE);
    run(&mut app, 0.6);
    assert_eq!((position(&mut app, "Bedroom Door"), prompt(&mut app).as_str()), (shut, "Locked"));
    for button in ["Key1", "Key9", "Key9", "Key9"] {
        click(&mut app, button);
    }
    run(&mut app, 0.2);
    assert_eq!(prompt(&mut app), "[E] Open");
    tap(&mut app, KeyCode::KeyE);
    run(&mut app, 1.0);
    assert!(position(&mut app, "Bedroom Door").distance(shut) > 0.4);
}

/// Everything Hands can take in the Apartment has the tag it looks for.
#[test]
fn the_apartments_pickups_are_tagged() {
    let level = Level::load(&level_path("Apartment")).unwrap();
    let pickups: Vec<_> = level.objects.iter().filter(|o| o.actor.as_ref().is_some_and(|a| a.class == "Pickup")).collect();
    assert_eq!(pickups.len(), 2);
    assert!(pickups.iter().all(|o| o.tags.iter().any(|t| t == "Pickup")));
}
