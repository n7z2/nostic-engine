use bevy::{
    animation::{animated_field, animation_curves::AnimatableCurve, AnimationTarget, AnimationTargetId},
    gltf::Gltf,
    math::curve::{ConstantCurve, Interval},
};
use serde::{Deserialize, Serialize};

use super::*;
use crate::{
    actor::{Actor, ActorAppExt, ActorContext, ActorData, ClassFields},
    anim::{AnimPlugin, ClipEntry, PlayAnimation},
    import::{reimport::events_changed, ClipEvent, ModelImports},
    level::{apply_object, object_data, spawn_object, LevelObjectData, ObjectComponentData, ObjectKind},
    testing::{run, stop, test_app_watched, test_app_with},
};

const FILE: &str = r#"(
    start: "Idle",
    values: [(name: "Speed", default: Number(0.0)), (name: "Hurt", default: Flag(false))],
    states: [
        (name: "Idle", plays: Clip("Idle")),
        (name: "Moving", plays: Blend(by: "Speed", clips: [(clip: "Walk", at: 1.0), (clip: "Idle", at: 0.0), (clip: "Run", at: 4.0)])),
        (name: "Flinch", plays: Clip("Flinch"), looping: false, speed: 2.0),
    ],
    transitions: [
        (from: "", to: "Flinch", when: [(value: "Hurt", test: On)], blend: 0.0),
        (from: "Idle", to: "Moving", when: [(value: "Speed", test: Above(0.1))], blend: 0.5),
        (from: "Moving", to: "Idle", when: [(value: "Speed", test: AtMost(0.1))], blend: 0.5),
        (from: "Flinch", to: "Idle", at_end: true, blend: 0.1),
    ],
)"#;

fn states() -> Arc<AnimationStates> {
    Arc::new(AnimationStates::from_text(FILE).unwrap())
}

fn app() -> App {
    app_of(false)
}

/// A game's app, or (`watched`) one whose files are watched as the editor's.
fn app_of(watched: bool) -> App {
    let plugins = (bevy::animation::AnimationPlugin, AnimPlugin);
    let mut app = if watched { test_app_watched(60.0, plugins) } else { test_app_with(60.0, plugins) };
    app.init_asset::<Gltf>().init_resource::<ModelImports>().init_resource::<Heard>().add_actor::<Listener>();
    app
}

/// The clips a model is given: each moves its bone to its own place along X, for
/// as long as it lasts.
const CLIPS: [(&str, f32, f32); 4] = [("Idle", 1.0, 0.0), ("Walk", 1.0, 2.0), ("Run", 0.5, 4.0), ("Flinch", 1.0, -1.0)];

/// A model with [`CLIPS`] and a bone, which starts with Idle: its file isn't there, so
/// its parts are put in here.
fn model(app: &mut App, class: bool) -> Entity {
    let kind = ObjectKind::Model { path: "Man.glb".into(), animated: true, autoplay: Some("Idle".into()) };
    let data = LevelObjectData::new("Man", Transform::IDENTITY, kind);
    let data = if class { data.with_actor(ActorData::new("Listener")) } else { data };
    let object = spawn_object(app.world_mut(), &data);
    let world = app.world_mut();
    let bone = AnimationTargetId::from_name(&Name::new("Bone"));
    let mut graph = AnimationGraph::new();
    let mut clips = HashMap::new();
    for (name, seconds, x) in CLIPS {
        let mut clip = AnimationClip::default();
        let curve = ConstantCurve::new(Interval::new(0.0, seconds).unwrap(), Vec3::X * x);
        clip.add_curve_to_target(bone, AnimatableCurve::new(animated_field!(Transform::translation), curve));
        clip.set_duration(seconds);
        let clip = world.resource_mut::<Assets<AnimationClip>>().add(clip);
        clips.insert(name.to_owned(), ClipEntry { node: graph.add_clip(clip.clone(), 1.0, graph.root), clip });
    }
    let graph = world.resource_mut::<Assets<AnimationGraph>>().add(graph);
    world.entity_mut(object).insert(AnimationLibrary { graph, clips, player: None });
    let armature = world.spawn((Name::new("Armature"), AnimationPlayer::default(), Transform::default(), ChildOf(object))).id();
    world.spawn((Name::new("Bone"), Transform::default(), AnimationTarget { id: bone, player: armature }, ChildOf(armature)));
    app.update();
    object
}

fn play(app: &App, model: Entity) -> &StatesPlay {
    app.world().get::<StatesPlay>(model).unwrap()
}

fn bone_x(app: &mut App) -> f32 {
    let mut bones = app.world_mut().query::<(&Name, &Transform)>();
    bones.iter(app.world()).find(|(name, _)| name.as_str() == "Bone").unwrap().1.translation.x
}

/// Each clip playing: its weight, its speed and how far through it is (0 to 1).
fn playing(app: &App, model: Entity) -> HashMap<String, (f32, f32, f32)> {
    let library = app.world().get::<AnimationLibrary>(model).unwrap();
    let player = app.world().get::<AnimationPlayer>(library.player.unwrap()).unwrap();
    let play = play(app, model);
    let built = play.built.as_ref().unwrap();
    let mut found = HashMap::new();
    for (state, nodes) in built.nodes.iter().enumerate() {
        for (nth, node) in nodes.iter().enumerate() {
            let Some((node, clip)) = node else { continue };
            let Some(active) = player.animation(*node) else { continue };
            let name = match &play.states.states[state].plays {
                AnimPlays::Clip(clip) => clip.clone(),
                AnimPlays::Blend { clips, .. } => format!("{} {}", play.states.states[state].name, clips[nth].clip),
            };
            let length = app.world().resource::<Assets<AnimationClip>>().get(clip).unwrap().duration();
            found.insert(name, (active.weight(), active.speed(), active.seek_time() / length));
        }
    }
    found
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.02
}

#[test]
fn a_file_is_read_and_what_doesnt_fit_is_said() {
    let states = states();
    assert!(states.problems().is_empty(), "{:?}", states.problems());
    assert_eq!((states.states[2].speed, states.states[2].looping, states.states[0].speed, states.transitions[1].blend), (2.0, false, 1.0, 0.5));
    assert_eq!(states.values[1].default, AnimValueKind::Flag(false));
    // What it leaves out is as Unreal's: a 0.2 s blend, a clip that loops at its own speed.
    let short = AnimationStates::from_text(r#"(states: [(name: "A", plays: Clip("a"))], transitions: [(to: "A")])"#).unwrap();
    assert_eq!((short.transitions[0].blend, short.states[0].looping, short.start()), (0.2, true, 0));

    let wrong = r#"(start: "Nowhere", values: [(name: "v"), (name: "v")], states: [(name: "A", plays: Blend(by: "w", clips: [])), (name: "A")],
        transitions: [(from: "B", to: "A", when: [(value: "x", test: Below(1.0))])])"#;
    let problems = AnimationStates::from_text(wrong).unwrap().problems().join("\n");
    for said in ["starts in \"Nowhere\"", "two states are called \"A\"", "blends by \"w\"", "two values are called \"v\"", "is from \"B\"", "tests \"x\""] {
        assert!(problems.contains(said), "{said} in {problems}");
    }
    assert!(AnimationStates::from_text("(states: [(name: 1)])").is_err());
    assert_eq!(AnimationStates::from_text("()").unwrap().problems(), ["it has no states"]);
}

#[test]
fn it_starts_in_its_start_and_goes_where_the_values_say() {
    let mut app = app();
    let man = model(&mut app, false);
    put_on(app.world_mut(), man, "Man.states.ron", states());
    app.update();
    assert_eq!(state_of(app.world(), man), "Idle");
    assert_eq!(bone_x(&mut app), 0.0);
    let clips = playing(&app, man);
    assert_eq!(clips.keys().collect::<Vec<_>>(), ["Idle"], "only the state it's in, in a graph of its own");
    assert_ne!(play(&app, man).built.as_ref().unwrap().graph, app.world().get::<AnimationLibrary>(man).unwrap().graph);
    run(&mut app, 0.5);
    assert!(near(time_in_state(app.world(), man), 0.5));

    // Over 0.5 s it fades into the blend, which is all Walk at 1 m/s.
    set_value(app.world_mut(), man, "Speed", 1.0);
    app.update();
    assert_eq!(state_of(app.world(), man), "Moving");
    assert!(time_in_state(app.world(), man) < 0.02);
    run(&mut app, 0.25);
    // (16 frames of 30.)
    let clips = playing(&app, man);
    let (idle, walk) = (clips["Idle"].0, clips["Moving Walk"].0);
    assert!(near(idle + walk, 1.0) && near(walk, 16.0 / 30.0), "half way: {clips:?}");
    assert!(near(bone_x(&mut app), 2.0 * walk), "{} at {walk}", bone_x(&mut app));
    run(&mut app, 0.3);
    assert!(near(bone_x(&mut app), 2.0), "{}", bone_x(&mut app));
    assert!(!playing(&app, man).contains_key("Idle"), "the state it left is stopped once it's gone");

    // Unknown values are nothing; a flag's 1 when on.
    set_value(app.world_mut(), man, "Nothing", 3.0);
    assert_eq!((value_of(app.world_mut(), man, "Nothing"), value_of(app.world_mut(), man, "Speed")), (0.0, 1.0));
    assert_eq!(play(&app, man).unknown, ["Nothing"], "said once");
    set_value(app.world_mut(), man, "Speed", f32::NAN);
    assert_eq!(value_of(app.world_mut(), man, "Speed"), 1.0, "not a number isn't taken");
}

#[test]
fn the_clips_of_a_blend_go_in_step_and_weigh_by_the_value() {
    let mut app = app();
    let man = model(&mut app, false);
    put_on(app.world_mut(), man, "Man.states.ron", states());
    set_value(app.world_mut(), man, "Speed", 2.5);
    run(&mut app, 1.0);
    // Half way from Walk (at 1) to Run (at 4): one time through both takes
    // 0.5 x 1 s + 0.5 x 0.5 s, each going through its own length in that time.
    let clips = playing(&app, man);
    let (walk, run_) = (clips["Moving Walk"], clips["Moving Run"]);
    assert!(near(walk.0, 0.5) && near(run_.0, 0.5), "{clips:?}");
    assert!(near(walk.1, 1.0 / 0.75) && near(run_.1, 0.5 / 0.75), "speeds: {clips:?}");
    assert!(near(walk.2, run_.2), "in step: {clips:?}");
    assert_eq!(clips["Moving Idle"].0, 0.0, "a clip far from the value weighs nothing");
    assert!(near(bone_x(&mut app), 3.0), "{}", bone_x(&mut app));
    // Beyond the ends, the nearest end's.
    set_value(app.world_mut(), man, "Speed", 9.0);
    run(&mut app, 0.1);
    assert!(near(bone_x(&mut app), 4.0), "{}", bone_x(&mut app));
}

#[test]
fn any_state_once_to_its_end_and_back_to_one_it_was_leaving() {
    let mut app = app();
    let man = model(&mut app, false);
    put_on(app.world_mut(), man, "Man.states.ron", states());
    app.update();
    // From any state, at once (no blend), played twice as fast, once.
    set_value(app.world_mut(), man, "Hurt", 1.0);
    app.update();
    assert_eq!(state_of(app.world(), man), "Flinch");
    set_value(app.world_mut(), man, "Hurt", 0.0);
    app.update();
    assert_eq!(bone_x(&mut app), -1.0);
    // Its clip is 1 s at twice the speed: 0.1 s before its end it goes back to Idle.
    run(&mut app, 0.35);
    assert_eq!(state_of(app.world(), man), "Flinch");
    run(&mut app, 0.1);
    assert_eq!(state_of(app.world(), man), "Idle");

    // Idle to Moving, and back to Idle before it has come in: from where Idle is.
    run(&mut app, 0.5);
    set_value(app.world_mut(), man, "Speed", 1.0);
    run(&mut app, 0.1);
    let idle = playing(&app, man)["Idle"].0;
    set_value(app.world_mut(), man, "Speed", 0.0);
    app.update();
    let now = playing(&app, man)["Idle"].0;
    assert!(now > idle - 0.05 && now < idle + 0.1, "it doesn't jump: {idle} -> {now}");
    assert_eq!(state_of(app.world(), man), "Idle");
    run(&mut app, 0.6);
    assert_eq!(bone_x(&mut app), 0.0);
}

#[test]
fn on_an_object_from_a_file_and_off_again_on_stop() {
    let mut app = app();
    let man = model(&mut app, false);
    let folder = std::env::temp_dir().join(format!("nos_states_{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let file = folder.join("Man.states.ron");
    std::fs::write(&file, FILE).unwrap();
    std::fs::write(folder.join("Empty.states.ron"), "(states: [])").unwrap();
    let file = file.to_string_lossy().into_owned();

    // Not a model; no file; a file without states.
    let thing = spawn_object(app.world_mut(), &LevelObjectData::new("Thing", Transform::IDENTITY, ObjectKind::Empty));
    assert!(!set_states(app.world_mut(), thing, &file));
    assert!(!set_states(app.world_mut(), man, "Nowhere.states.ron"));
    assert!(!set_states(app.world_mut(), man, &folder.join("Empty.states.ron").to_string_lossy()));
    assert!(app.world().get::<StatesPlay>(man).is_none());

    assert!(set_states(app.world_mut(), man, &file));
    assert_eq!((states_of(app.world(), man), state_of(app.world(), man)), (file.clone(), "Idle".to_owned()));
    set_value(app.world_mut(), man, "Speed", 1.0);
    run(&mut app, 1.0);
    assert!(near(bone_x(&mut app), 2.0));
    // A clip asked for by the editor isn't played over them.
    app.world_mut().entity_mut(man).insert(PlayAnimation::looping("Run"));
    run(&mut app, 0.1);
    assert!(near(bone_x(&mut app), 2.0) && app.world().get::<PlayAnimation>(man).is_none());

    // "" takes them off: its own clip again, in its own graph.
    assert!(set_states(app.world_mut(), man, ""));
    app.update();
    assert_eq!(states_of(app.world(), man), "");
    let library = app.world().get::<AnimationLibrary>(man).unwrap().clone();
    assert_eq!(app.world().get::<AnimationGraphHandle>(library.player.unwrap()).unwrap().0, library.graph);
    assert_eq!(bone_x(&mut app), 0.0);

    // Stop takes them off too.
    assert!(set_states(app.world_mut(), man, &file));
    set_value(app.world_mut(), man, "Speed", 1.0);
    run(&mut app, 1.0);
    stop(&mut app);
    app.update();
    assert!(app.world().get::<StatesPlay>(man).is_none());
    assert_eq!(bone_x(&mut app), 0.0);
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn an_object_s_model_component_plays_them() {
    let mut app = app();
    let man = model(&mut app, false);
    let holder = spawn_object(app.world_mut(), &LevelObjectData::new("Holder", Transform::IDENTITY, ObjectKind::Empty));
    app.world_mut().entity_mut(man).insert((crate::level::ObjectComponent { name: "Body".into(), kind: ObjectKind::Model { path: "Man.glb".into(), animated: true, autoplay: None } }, ChildOf(holder)));
    app.update();
    assert_eq!(model_of(app.world(), holder), Some(man));
    let states = states();
    put_on(app.world_mut(), man, "Man.states.ron", states);
    set_value(app.world_mut(), holder, "Speed", 4.0);
    assert_eq!(value_of(app.world_mut(), man, "Speed"), 4.0, "the object's is its component's");
    assert_eq!(state_of(app.world(), holder), "Idle");
}

#[derive(Resource, Default)]
struct Heard(Vec<String>);

/// Writes down the events it's told.
#[derive(Component, Default, Serialize, Deserialize, ClassFields)]
#[serde(default)]
struct Listener {}

impl Actor for Listener {
    fn on_event(&mut self, ctx: &mut ActorContext, name: &str, _: Entity) {
        ctx.ecs.resource_mut::<Heard>().0.push(name.to_owned());
    }
}

/// Only the clip that weighs most in the state it's in tells its events.
#[test]
fn the_leading_clip_tells_its_events() {
    let mut app = app();
    let man = model(&mut app, true);
    let event = |name: &str, clip: &str| ClipEvent { name: name.into(), clip: clip.into(), at: 0.25 };
    events_changed(app.world_mut(), "Man.glb", &[event("idle step", "Idle"), event("walk step", "Walk"), event("run step", "Run")]);
    put_on(app.world_mut(), man, "Man.states.ron", states());
    set_value(app.world_mut(), man, "Speed", 3.0);
    run(&mut app, 2.0);
    let heard = std::mem::take(&mut app.world_mut().resource_mut::<Heard>().0);
    // Moving's clips: Run weighs 2/3 at 3 m/s, one time through takes 2/3 s.
    let runs = heard.iter().filter(|h| *h == "run step").count();
    assert!(heard.iter().all(|h| h == "run step" || h == "idle step"), "{heard:?}");
    assert!((2..=4).contains(&runs), "{heard:?}");
}

/// A transition at the end of a looping state, with no blend, is taken as it first goes
/// round, at any frame rate (Unreal's automatic rule, each time round).
#[test]
fn the_end_of_a_looping_state_is_reached_at_any_frame_rate() {
    let file = r#"(start: "Loop", states: [(name: "Loop", plays: Clip("Walk")), (name: "Idle", plays: Clip("Idle"))],
        transitions: [(from: "Loop", to: "Idle", at_end: true, blend: 0.0)])"#;
    for fps in [30.0, 60.0] {
        let mut app = test_app_with(fps, (bevy::animation::AnimationPlugin, AnimPlugin));
        app.init_asset::<Gltf>().init_resource::<ModelImports>().init_resource::<Heard>().add_actor::<Listener>();
        let man = model(&mut app, false);
        put_on(app.world_mut(), man, "Loop.states.ron", Arc::new(AnimationStates::from_text(file).unwrap()));
        let mut frames = 0;
        while state_of(app.world(), man) == "Loop" && frames < 3 * fps as u32 {
            app.update();
            frames += 1;
        }
        // Walk is 1 s long: it goes round in the frame that plays past 1 s.
        let seconds = frames as f64 / fps;
        assert!(seconds > 1.0 - 1.5 / fps && seconds <= 1.0 + 1.5 / fps, "at {fps} fps after {seconds} s");
        assert_eq!(state_of(app.world(), man), "Idle");
    }
}

#[test]
fn a_file_is_written_as_it_reads_leaving_out_whats_usual() {
    let mut states = (*states()).clone();
    states.preview_model = "Characters/Man.glb".into();
    states.states[0].start_again = true;
    let text = states.to_text();
    assert_eq!(AnimationStates::from_text(&text).unwrap(), states, "{text}");
    assert!(text.contains("start_again: true") && text.contains("preview_model: \"Characters/Man.glb\""), "{text}");
    // A state of its own line, and as usual left out: speed 1, looping, not starting again,
    // from any state, no tests, not at the end.
    assert!(text.lines().any(|line| line.trim_start().starts_with("(name: \"Idle\"")), "{text}");
    assert!(!text.contains("speed: 1.0") && !text.contains("looping: true") && !text.contains("start_again: false"), "{text}");
    assert!(!text.contains("from: \"\"") && !text.contains("when: []") && !text.contains("at_end: false"), "{text}");
    assert!(text.contains("looping: false") && text.contains("speed: 2.0") && text.contains("at_end: true"), "{text}");
    assert!(!AnimationStates::default().to_text().contains("preview_model"));
}

/// Idle, Moving, then back to Idle while it's still fading out of it.
fn back_to_idle(start_again: bool) -> (f32, f32) {
    let mut app = app();
    let man = model(&mut app, false);
    let mut states = (*states()).clone();
    states.states[0].start_again = start_again;
    put_on(app.world_mut(), man, "Man.states.ron", Arc::new(states));
    run(&mut app, 0.3);
    set_value(app.world_mut(), man, "Speed", 1.0);
    run(&mut app, 0.1);
    set_value(app.world_mut(), man, "Speed", 0.0);
    app.update();
    assert_eq!(state_of(app.world(), man), "Idle");
    let (weight, _, phase) = playing(&app, man)["Idle"];
    (weight, phase)
}

#[test]
fn a_state_that_says_so_starts_again_on_entry() {
    // As before: on from where it was, fading back from what it showed.
    let (weight, phase) = back_to_idle(false);
    assert!(phase > 0.35 && weight > 0.7, "on from where it was: {phase} at {weight}");
    // Starting again: from its start, faded in from nothing.
    let (weight, phase) = back_to_idle(true);
    assert!(phase < 0.05 && weight < 0.1, "from its start: {phase} at {weight}");
}

#[test]
fn a_file_changed_while_it_plays_is_taken_over_where_it_is() {
    let mut app = app();
    let man = model(&mut app, false);
    put_on(app.world_mut(), man, "Man.states.ron", states());
    set_value(app.world_mut(), man, "Speed", 2.5);
    run(&mut app, 0.6);
    assert_eq!(state_of(app.world(), man), "Moving");
    let (graph, phase) = (play(&app, man).built.as_ref().unwrap().graph.clone(), play(&app, man).current.phase);

    let mut now = (*states()).clone();
    now.values.remove(1);
    now.values.push(AnimValue { name: "Tired".into(), default: AnimValueKind::Number(5.0) });
    now.states.swap(0, 2);
    app.world_mut().get_mut::<StatesPlay>(man).unwrap().take_over(Arc::new(now));
    assert_eq!((value_of(app.world_mut(), man, "Speed"), value_of(app.world_mut(), man, "Tired")), (2.5, 5.0), "values kept by name");
    assert_eq!((state_of(app.world(), man), play(&app, man).current.phase), ("Moving".into(), phase), "on from where it was");
    app.update();
    assert_ne!(play(&app, man).built.as_ref().unwrap().graph, graph, "a graph of the new file's");
    assert!(near(bone_x(&mut app), 3.0), "{}", bone_x(&mut app));

    // A state it's in that's gone: the start.
    let mut gone = (*play(&app, man).states).clone();
    gone.states.retain(|state| state.name != "Moving");
    app.world_mut().get_mut::<StatesPlay>(man).unwrap().take_over(Arc::new(gone));
    assert_eq!(state_of(app.world(), man), "Idle");
}

/// A frame of a tool's look at the man, `dt` seconds on.
fn look_frame(app: &mut App, man: Entity, look: &mut LookPlay, wanted: &mut StatesLook, dt: f32) -> bool {
    let library = app.world().get::<AnimationLibrary>(man).unwrap().clone();
    let player = library.player.unwrap();
    let world = app.world_mut();
    if world.get::<AnimationGraphHandle>(player).is_none() {
        world.entity_mut(player).insert(AnimationGraphHandle(library.graph.clone()));
    }
    world.resource_scope(|world, mut graphs: Mut<Assets<AnimationGraph>>| {
        world.resource_scope(|world, clips: Mut<Assets<AnimationClip>>| {
            let mut query = world.query::<(&mut AnimationPlayer, &mut AnimationGraphHandle)>();
            let (mut animations, mut graph) = query.get_mut(world, player).unwrap();
            play_look(look, wanted, &library, (player, &mut animations, &mut graph), &mut graphs, &clips, dt)
        })
    })
}

#[test]
fn a_tool_plays_them_on_a_model_it_looks_at() {
    let mut app = app();
    let man = model(&mut app, false);
    let (mut look, mut wanted) = (LookPlay::default(), StatesLook::new(states()));
    wanted.values = vec![("Speed".into(), 2.5)];
    assert!(look_frame(&mut app, man, &mut look, &mut wanted, 0.1));
    assert_eq!(wanted.state, "Moving", "its values are the tool's");
    assert!(app.world().get::<StatesPlay>(man).is_none(), "not the game's");
    for _ in 0..5 {
        assert!(look_frame(&mut app, man, &mut look, &mut wanted, 0.1));
    }
    assert!(near(wanted.time, 0.6), "{}", wanted.time);
    let player = app.world().get::<AnimationLibrary>(man).unwrap().player.unwrap();
    let animations = app.world().get::<AnimationPlayer>(player).unwrap();
    assert!(animations.playing_animations().all(|(_, active)| active.is_paused()), "where it has them, not further");

    // Stopped, nothing moves; a value or the file changed, it does.
    wanted.playing = false;
    assert!(!look_frame(&mut app, man, &mut look, &mut wanted, 0.1));
    assert!(near(wanted.time, 0.6));
    wanted.values[0].1 = 3.0;
    assert!(look_frame(&mut app, man, &mut look, &mut wanted, 0.1));
    assert!(!look_frame(&mut app, man, &mut look, &mut wanted, 0.1));
    let mut edited = (*wanted.states).clone();
    edited.states[1].speed = 2.0;
    wanted.states = Arc::new(edited);
    assert!(look_frame(&mut app, man, &mut look, &mut wanted, 0.1));
    assert_eq!(wanted.state, "Moving", "on where it was");

    // Started over: its start, its values as the tool has them.
    (wanted.start_over, wanted.playing) = (1, true);
    assert!(look_frame(&mut app, man, &mut look, &mut wanted, 0.0));
    assert_eq!((wanted.state.as_str(), wanted.time), ("Idle", 0.0));
}

#[test]
fn a_tool_plays_nothing_of_a_file_with_no_states() {
    let mut app = app();
    let man = model(&mut app, false);
    let (mut look, mut wanted) = (LookPlay::default(), StatesLook::new(Arc::new(AnimationStates::default())));
    assert!(!look_frame(&mut app, man, &mut look, &mut wanted, 0.1), "nothing to show");
    assert!(!look.is_playing());
    assert_eq!((wanted.state.as_str(), wanted.time), ("", 0.0));

    // One playing emptied: it stops, in no state; given states again, it plays them.
    let mut wanted = StatesLook::new(states());
    assert!(look_frame(&mut app, man, &mut look, &mut wanted, 0.1));
    assert_eq!(wanted.state, "Idle");
    let playing = (*wanted.states).clone();
    let mut emptied = playing.clone();
    emptied.states.clear();
    wanted.states = Arc::new(emptied.clone());
    assert!(look_frame(&mut app, man, &mut look, &mut wanted, 0.1), "it stops");
    assert!(!look.is_playing());
    assert_eq!((wanted.state.as_str(), wanted.time), ("", 0.0));
    let player = app.world().get::<AnimationLibrary>(man).unwrap().player.unwrap();
    assert_eq!(app.world().get::<AnimationPlayer>(player).unwrap().playing_animations().count(), 0);
    assert!(!look_frame(&mut app, man, &mut look, &mut wanted, 0.1));
    wanted.states = Arc::new(playing);
    assert!(look_frame(&mut app, man, &mut look, &mut wanted, 0.1));
    assert_eq!(wanted.state, "Idle");

    // (Taken over by one with none, a game's goes on as it was.)
    let mut play = StatesPlay::new("", states());
    play.take_over(Arc::new(emptied));
    assert_eq!(play.state(), "Idle");
}

/// Its Animation States in the level, as saved: a model's own and a model component's,
/// carried to and from Properties, among its files' paths; older levels read as before.
#[test]
fn a_model_and_a_model_component_keep_their_animation_states() {
    let kind = ObjectKind::Model { path: "Man.glb".into(), animated: true, autoplay: None };
    let older = ron::to_string(&LevelObjectData::new("Man", Transform::IDENTITY, kind)).unwrap();
    assert!(!older.contains("animation_states"), "not written when none: as older levels are");
    let mut man: LevelObjectData = ron::from_str(&older).unwrap();
    assert_eq!(man.animation_states, "");
    man.animation_states = "Man.states.ron".into();
    let mut body = ObjectComponentData::new("Model", "Body").unwrap();
    body.animation_states = "Body.states.ron".into();
    assert_eq!(body.as_object().animation_states, "Body.states.ron", "shown in Properties");
    let mut edited = body.as_object();
    edited.animation_states = "Other.states.ron".into();
    body.take_settings(&edited);
    assert_eq!(body.animation_states, "Other.states.ron", "and taken back");
    man.components.push(body);
    let read: LevelObjectData = ron::from_str(&ron::to_string(&man).unwrap()).unwrap();
    assert_eq!(read, man);
    let older = ron::to_string(&ObjectComponentData::new("Model", "Body").unwrap()).unwrap();
    assert!(!older.contains("animation_states"), "a component's not written when none");
    assert_eq!(ron::from_str::<ObjectComponentData>(&older).unwrap().animation_states, "", "nor needed to read it");
    let paths: Vec<String> = man.asset_paths_mut().into_iter().map(|path| path.clone()).collect();
    assert!(paths.contains(&"Man.states.ron".to_owned()) && paths.contains(&"Other.states.ron".to_owned()), "{paths:?}");
}

/// A model of the level with Animation States plays them from the start of play, keeps
/// them in its data, and in the editor goes on with its file when it changes while
/// playing; a model component's too.
#[test]
fn a_model_of_the_level_plays_its_animation_states_and_a_changed_file() {
    let mut app = app_of(true);
    let man = model(&mut app, false);
    let folder = std::env::temp_dir().join(format!("nos_level_states_{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("Man.states.ron");
    std::fs::write(&path, FILE).unwrap();
    let file = path.to_string_lossy().into_owned();
    assert!(app.world().get::<StatesPlay>(man).is_none(), "none set");

    // Given while playing, from the next Play (as kept with Keep Changes).
    let mut data = object_data(app.world().entity(man)).unwrap();
    data.animation_states = file.clone();
    assert!(apply_object(app.world_mut(), man, &data));
    app.update();
    assert!(app.world().get::<StatesPlay>(man).is_none(), "not while playing");
    stop(&mut app);
    apply_object(app.world_mut(), man, &data);
    app.world_mut().resource_mut::<NextState<EngineMode>>().set(EngineMode::Playing);
    app.update();
    app.update();
    assert_eq!((states_of(app.world(), man), state_of(app.world(), man)), (file.clone(), "Idle".to_owned()));
    assert_eq!(object_data(app.world().entity(man)).unwrap().animation_states, file, "kept in its data");
    set_value(app.world_mut(), man, "Speed", 2.5);
    run(&mut app, 0.6);
    assert_eq!(state_of(app.world(), man), "Moving");

    // Saved changed: read again, on from where it is.
    std::fs::write(&path, FILE.replace(r#"(name: "Idle", plays: Clip("Idle"))"#, r#"(name: "Idle", plays: Clip("Idle"), speed: 3.0)"#)).unwrap();
    run(&mut app, 1.2);
    assert_eq!((play(&app, man).states.states[0].speed, state_of(app.world(), man)), (3.0, "Moving".to_owned()));
    assert!(near(value_of(app.world_mut(), man, "Speed"), 2.5), "its values kept");
    // One that can't be read, or has no states, isn't taken: it plays on.
    for broken in ["(states: [", "(states: [])"] {
        std::fs::write(&path, broken).unwrap();
        run(&mut app, 1.2);
        assert_eq!((play(&app, man).states.states.len(), state_of(app.world(), man)), (3, "Moving".to_owned()));
    }

    // A model component's, made while playing.
    let mut holder = LevelObjectData::new("Holder", Transform::IDENTITY, ObjectKind::Empty);
    let mut body = ObjectComponentData::new("Model", "Body").unwrap();
    body.kind = ObjectKind::Model { path: "Man.glb".into(), animated: true, autoplay: None };
    body.animation_states = file.clone();
    holder.components.push(body);
    let holder = spawn_object(app.world_mut(), &holder);
    app.update();
    assert_eq!(states_of(app.world(), holder), file, "its component plays them");
    assert_eq!(object_data(app.world().entity(holder)).unwrap().components[0].animation_states, file);

    // Taken off by game code, it stays off; Stop takes them off.
    assert!(set_states(app.world_mut(), man, ""));
    run(&mut app, 0.1);
    assert!(app.world().get::<StatesPlay>(man).is_none());
    stop(&mut app);
    app.update();
    assert!(app.world().get::<StatesStarted>(man).is_none(), "begun again next play");
    std::fs::remove_dir_all(&folder).unwrap();
}

/// A game doesn't watch its files: one changed while playing isn't read again.
#[test]
fn a_game_doesnt_read_a_changed_file_again() {
    let mut app = app();
    let man = model(&mut app, false);
    let folder = std::env::temp_dir().join(format!("nos_game_states_{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("Man.states.ron");
    std::fs::write(&path, FILE).unwrap();
    assert!(set_states(app.world_mut(), man, &path.to_string_lossy()));
    run(&mut app, 0.1);
    std::fs::write(&path, FILE.replace(r#"(name: "Idle", plays: Clip("Idle"))"#, r#"(name: "Idle", plays: Clip("Idle"), speed: 3.0)"#)).unwrap();
    run(&mut app, 1.5);
    assert_eq!(play(&app, man).states.states[0].speed, 1.0, "as it was read");
    std::fs::remove_dir_all(&folder).unwrap();
}
