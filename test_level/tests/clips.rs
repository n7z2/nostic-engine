//! What the Apartment's own models have besides their meshes: the wall clock's clip with
//! its events, and the tape's grip. Their real files, read as in the game.

use super::*;
use nos_engine::{anim::{AnimPlugin, AnimationLibrary}, models::{ModelLoaderPlugin, ModelsPlugin}, sound::Voice};

const CLOCK: &str = "Meshes/Living Room/Living Room Props/wall_clock.glb";
/// As the level's clock has them.
const CLOCK_SOUNDS: [(&str, &str); 2] = [("tick_sound", "\"Sounds/Clock/tick.wav\""), ("tock_sound", "\"Sounds/Clock/tock.wav\"")];
const TAPE: &str = "Meshes/Living Room/Living Room Props/vhs_tape.glb";
const FRIDGE: &str = "Meshes/Kitchen/Kitchen Furniture/fridge.glb";
const STOOL: &str = "Meshes/Kitchen/Kitchen Furniture/stool.glb";
const SOFA: &str = "Meshes/Living Room/Living Room Furniture/sofa.glb";

/// An app that reads models, as `import`'s own tests make one.
fn model_app() -> App {
    let mut app = game_app((GamePlugin, bevy::scene::ScenePlugin, bevy::render::mesh::MeshPlugin, bevy::animation::AnimationPlugin, AnimPlugin, ModelLoaderPlugin, ModelsPlugin));
    app.init_asset::<StandardMaterial>()
        .register_type::<MeshMaterial3d<StandardMaterial>>()
        .register_type::<Visibility>()
        .register_type::<InheritedVisibility>()
        .register_type::<ViewVisibility>()
        .register_type::<Mesh3d>()
        .register_type::<bevy::render::primitives::Aabb>();
    app
}

fn model(name: &str, path: &str, animated: bool, at: Transform, class: &str, fields: &[(&str, &str)]) -> LevelObjectData {
    let kind = ObjectKind::Model { path: path.into(), animated, autoplay: None };
    LevelObjectData::new(name, at, kind).with_actor(actor(class, fields))
}

/// Frames go on, with no time passing in the game, until `there` gives something.
fn until<T>(app: &mut App, why: &str, there: impl Fn(&mut App) -> Option<T>) -> T {
    nos_engine::pause::set_held(app.world_mut(), true);
    let start = std::time::Instant::now();
    loop {
        app.update();
        if let Some(found) = there(app) {
            nos_engine::pause::set_held(app.world_mut(), false);
            return found;
        }
        assert!(start.elapsed().as_secs() < 30, "{why}");
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}

/// How far the pendulum is out, in degrees.
fn pendulum(app: &mut App) -> f32 {
    let mut parts = app.world_mut().query::<(&Name, &Transform)>();
    let (_, at) = parts.iter(app.world()).find(|(name, _)| name.as_str() == "Pendulum").unwrap();
    at.rotation.to_euler(EulerRot::XYZ).2.to_degrees()
}

/// Its sounds are on the frames its pendulum goes through the middle, one of each in every
/// swing there and back.
#[test]
fn the_wall_clock_is_heard_as_its_pendulum_passes_the_middle() {
    let mut app = model_app();
    let clock = spawn_object(app.world_mut(), &model("Wall Clock", CLOCK, true, Transform::from_xyz(0.0, 1.6, -2.0), "Clock", &CLOCK_SOUNDS));
    until(&mut app, "the clock was never read", |app| app.world().get::<AnimationLibrary>(clock)?.player);
    let (mut known, mut heard) = (Vec::<Entity>::new(), Vec::new());
    for _ in 0..60 * 6 {
        app.update();
        let mut voices = app.world_mut().query::<(Entity, &Voice)>();
        let new: Vec<_> = voices.iter(app.world()).filter(|(voice, _)| !known.contains(voice)).map(|(voice, of)| (voice, of.sound().to_owned(), of.place())).collect();
        for (voice, sound, place) in new {
            known.push(voice);
            assert_eq!(place, SoundPlace::On(clock), "from the clock itself");
            heard.push(sound);
            let out = pendulum(&mut app);
            assert!(out.abs() < 1.5, "{out} degrees out");
        }
    }
    let wanted = ["Sounds/Clock/tick.wav", "Sounds/Clock/tock.wav"].repeat(3);
    assert_eq!(heard, wanted);
    for sound in wanted {
        assert!(asset_root().join(sound).is_file());
    }
}

/// The tape is held by its middle, the point added to its model, whichever way it lies.
#[test]
fn the_tape_is_held_by_its_grip() {
    for turn in [Quat::IDENTITY, Quat::from_xyzw(-0.5, 0.5, 0.5, 0.5)] {
        let mut app = model_app();
        app.world_mut().spawn(player_camera());
        let middle = Vec3::new(0.0, 1.6, -1.2);
        let grip = Vec3::new(0.0, 0.0515, 0.0);
        let mut tape = model("Tape", TAPE, false, Transform::from_translation(middle - turn * grip).with_rotation(turn), "Pickup", &[]);
        tape.tags = vec!["Pickup".into()];
        for object in [floor(), player(Vec3::ZERO), hands(), tape] {
            spawn_object(app.world_mut(), &object);
        }
        until(&mut app, "the tape was never read", |app| {
            let mut parts = app.world_mut().query::<&Name>();
            parts.iter(app.world()).any(|name| name.as_str() == "vhs_tape").then_some(())
        });
        run(&mut app, 0.5);
        assert_eq!(prompt(&mut app), "[E] Pick up", "{turn}");
        tap(&mut app, KeyCode::KeyE);
        run(&mut app, 0.1);
        let mut players = app.world_mut().query_filtered::<(&Transform, &Character), With<PlayerController>>();
        let (at, character) = players.single(app.world()).unwrap();
        let in_hands = at.translation + Vec3::new(0.0, character.eye_height - 0.2, -0.55);
        let mut query = app.world_mut().query::<(&Name, &GlobalTransform)>();
        let (_, tape) = query.iter(app.world()).find(|(name, _)| name.as_str() == "Tape").unwrap();
        let held = tape.transform_point(grip);
        assert!(held.distance(in_hands) < 0.01, "{turn}: held at {held}, not {in_hands}");
    }
}

/// The fridge is solid as boxes and the stools as their hulls, as their import settings
/// say, not as their triangles: nothing catches on a handle or between the legs. Each of
/// the fridge's parts is a box: its body, and its handles one between them, so just in
/// front of the door, between the two handles where its triangles have nothing, is the
/// top of the handles' box.
#[test]
fn the_fridge_is_solid_as_a_box_and_the_stools_as_hulls() {
    use nos_engine::{character::place_to_stand, import::{ModelCollision, ModelImports}};
    let mut app = model_app();
    let fridge = LevelObjectData::new("Fridge", Transform::default(), ObjectKind::Model { path: FRIDGE.into(), animated: false, autoplay: None });
    let stool = LevelObjectData::new("Stool", Transform::from_xyz(3.0, 0.0, 0.0), ObjectKind::Model { path: STOOL.into(), animated: false, autoplay: None });
    for object in [floor(), fridge, stool, LevelObjectData::new("Player", Transform::from_xyz(0.0, 0.0, 5.0), ObjectKind::Player)] {
        spawn_object(app.world_mut(), &object);
    }
    until(&mut app, "the fridge and stool were never read", |app| {
        let mut parts = app.world_mut().query_filtered::<&Name, With<Mesh3d>>();
        let names: Vec<String> = parts.iter(app.world()).map(|name| name.to_string()).collect();
        (names.iter().any(|name| name.starts_with("fridge")) && names.iter().any(|name| name.starts_with("stool"))).then_some(())
    });
    let files = app.world().resource::<ModelImports>();
    assert_eq!([FRIDGE, STOOL].map(|model| files.of(model).collision), [ModelCollision::Box, ModelCollision::Hull]);
    run(&mut app, 0.1);
    let world = app.world_mut();
    let player = world.query_filtered::<Entity, With<Character>>().single(world).unwrap();
    let mut on = |x: f32, z: f32| {
        let down = Ray3d::new(Vec3::new(x, 5.0, z), Dir3::NEG_Y);
        place_to_stand(world, player, down).map(|place| (place.y * 100.0).round() / 100.0)
    };
    assert_eq!(on(0.0, 0.0), Ok(1.79), "on the fridge's body, as high as it is");
    assert_eq!(on(0.0, 0.37), Ok(1.65), "on the box round the handles, between them");
}

/// The sofa is solid as the four `UCX_` boxes made with it in Blender (make_furniture.py:
/// its seat, back and arms), not as its triangles, and they're never drawn: on the seat
/// between its two cushions, where its bevelled triangles dip, is the seat box's top.
#[test]
fn the_sofa_is_solid_as_its_collision_parts_from_blender() {
    use nos_engine::character::place_to_stand;
    let mut app = model_app();
    let sofa = LevelObjectData::new("Sofa", Transform::default(), ObjectKind::Model { path: SOFA.into(), animated: false, autoplay: None });
    for object in [floor(), sofa, LevelObjectData::new("Player", Transform::from_xyz(0.0, 0.0, 5.0), ObjectKind::Player)] {
        spawn_object(app.world_mut(), &object);
    }
    let drawn = until(&mut app, "the sofa was never read", |app| {
        let mut parts = app.world_mut().query_filtered::<&Name, With<Mesh3d>>();
        let names: Vec<String> = parts.iter(app.world()).map(|name| name.to_string()).collect();
        names.iter().any(|name| name.starts_with("sofa")).then_some(names)
    });
    assert!(drawn.iter().all(|name| !name.to_lowercase().starts_with("ucx_")), "its collision parts aren't drawn: {drawn:?}");
    run(&mut app, 0.1);
    let world = app.world_mut();
    let player = world.query_filtered::<Entity, With<Character>>().single(world).unwrap();
    let mut on = |x: f32, z: f32| {
        let down = Ray3d::new(Vec3::new(x, 5.0, z), Dir3::NEG_Y);
        place_to_stand(world, player, down).map(|place| (place.y * 100.0).round() / 100.0)
    };
    assert_eq!(on(0.0, 0.1), Ok(0.48), "on the seat's box, between the cushions");
    assert_eq!(on(0.5, -0.3), Ok(0.88), "on the back's box");
    assert_eq!(on(1.0, 0.0), Ok(0.64), "on an arm's box");
}

extern "C" {
    /// The test-only C++ class in tests/cpp/StatesProbe.cpp.
    fn states_probe_test_classes(count: *mut u32) -> *const *const nos_engine::actor::cpp::NosClass;
}

/// C++ plays animation states on its object's model, sets and reads their values, sees
/// the state it's in change as they say and takes them off (tests/cpp/StatesProbe.cpp).
/// The model's clips are put in here, as its file isn't there.
#[test]
fn cpp_plays_animation_states_on_its_model() {
    use nos_engine::anim::ClipEntry;
    let folder = std::env::temp_dir().join(format!("nos_states_probe_{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let file = folder.join("Probe.states.ron");
    std::fs::write(
        &file,
        r#"(start: "Idle", values: [(name: "Speed"), (name: "Hurt", default: Flag(false))],
            states: [(name: "Idle", plays: Clip("Idle")), (name: "Moving", plays: Blend(by: "Speed", clips: [(clip: "Idle", at: 0.0), (clip: "Walk", at: 1.0)])),
                     (name: "Flinch", plays: Clip("Walk"), looping: false)],
            transitions: [(to: "Flinch", when: [(value: "Hurt", test: On)]), (from: "Idle", to: "Moving", when: [(value: "Speed", test: Above(0.1))])])"#,
    )
    .unwrap();
    let file = file.to_string_lossy().into_owned();

    let mut app = test_app_with(60.0, (GamePlugin, bevy::animation::AnimationPlugin, AnimPlugin));
    app.init_asset::<bevy::gltf::Gltf>().add_cpp_game(states_probe_test_classes);
    let kind = ObjectKind::Model { path: "Probe.glb".into(), animated: true, autoplay: Some("Idle".into()) };
    let data = LevelObjectData::new("Probe", Transform::IDENTITY, kind).with_actor(actor("StatesProbe", &[("states", &format!("{file:?}"))]));
    // Its clips before its class begins.
    let probe = spawn_object(app.world_mut(), &data);
    let world = app.world_mut();
    let mut graph = AnimationGraph::new();
    let mut clips = std::collections::HashMap::new();
    for name in ["Idle", "Walk"] {
        let mut clip = AnimationClip::default();
        clip.set_duration(1.0);
        let clip = world.resource_mut::<Assets<AnimationClip>>().add(clip);
        clips.insert(name.to_owned(), ClipEntry { node: graph.add_clip(clip.clone(), 1.0, graph.root), clip });
    }
    let graph = world.resource_mut::<Assets<AnimationGraph>>().add(graph);
    world.entity_mut(probe).insert(AnimationLibrary { graph, clips, player: None });
    world.spawn((Name::new("Armature"), AnimationPlayer::default(), Transform::default(), ChildOf(probe)));
    run(&mut app, 0.5);
    let registry = app.world().resource::<nos_engine::actor::ActorRegistry>();
    assert_eq!(registry.0["StatesProbe"].info("states").asset, Some(nos_engine::actor::AssetKind::AnimationStates), "picked as a file of them");
    let mut tags = app.world().get::<nos_engine::level::Tags>(probe).map(|t| t.0.clone()).unwrap_or_default();
    tags.sort();
    assert_eq!(tags, ["File", "Hurt Flinch", "In Idle", "NoFile", "Off", "Set", "Then Moving", "Timed", "Unknown 0", "Values"]);
    std::fs::remove_dir_all(&folder).unwrap();
}

const STALKER: &str = "Characters/stalker.glb";
const STALKER_STATES: &str = "Characters/Stalker.states.ron";

/// The Stalker's model (made by `tools/make_stalker.py`) has its three clips, its
/// Animation States blend only those, and its class tells them how fast it goes:
/// walking to the player it sees, behind their back, its `speed` is its own; turned to, it stands and
/// it's 0, its clips blending to Idle.
#[test]
fn the_stalker_blends_its_clips_by_how_fast_it_goes() {
    use nos_engine::anim::states::{state_of, value_of, AnimationStates};
    let mut app = model_app();
    app.world_mut().spawn(player_camera());
    spawn_object(app.world_mut(), &floor());
    spawn_object(app.world_mut(), &player(Vec3::ZERO));
    let mut data = model("Stalker", STALKER, true, Transform::from_xyz(0.0, 0.0, 9.0), "Stalker", &[("speed", "1.6")]);
    data.animation_states = STALKER_STATES.into();
    // It sees the player ahead of it (Properties > Perception > Sight, as placed).
    data.perception = nos_engine::actor::Perception { sight: Some(Default::default()), hearing: None };
    let stalker = spawn_object(app.world_mut(), &data);
    let clips = until(&mut app, "the Stalker was never read", |app| {
        let library = app.world().get::<AnimationLibrary>(stalker)?;
        library.player.map(|_| library.clip_names())
    });
    assert_eq!(clips, ["Idle", "Run", "Walk"]);
    let states = AnimationStates::from_text(&std::fs::read_to_string(asset_root().join(STALKER_STATES)).unwrap()).unwrap();
    assert!(states.problems().is_empty(), "{:?}", states.problems());
    assert_eq!(states.preview_model, STALKER);

    run(&mut app, 1.5);
    assert_eq!(state_of(app.world(), stalker), "Locomotion");
    let walking = value_of(app.world_mut(), stalker, "speed");
    assert!((walking - 1.6).abs() < 0.05, "as fast as it walks: {walking}");
    assert!(position(&mut app, "Stalker").z < 8.0, "on its way");
    // Seen: it stops.
    turn(&mut app, std::f32::consts::PI);
    run(&mut app, 0.3);
    assert_eq!(value_of(app.world_mut(), stalker, "speed"), 0.0);
}
