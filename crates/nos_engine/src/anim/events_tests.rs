use std::time::Duration;

use bevy::{gltf::Gltf, time::TimeUpdateStrategy};
use serde::{Deserialize, Serialize};

use super::*;
use crate::{
    actor::{Actor, ActorAppExt, ActorContext, AttachRules, ClassFields},
    anim::{sequence::{ActiveSequence, Sequence}, AnimPlugin, ClipEntry, ClipFacts, PlayAnimation},
    import::{reimport::events_changed, trouble_with_events, EventTrouble},
    level::{spawn_object, LevelObjectData, ObjectKind},
    pause::{set_held, set_paused},
    testing::test_app_with,
};

fn event(name: &str, clip: &str, at: f32) -> ClipEvent {
    ClipEvent { name: name.into(), clip: clip.into(), at }
}

/// Events at the start, in the middle (two at one time) and at the very end.
fn four() -> Vec<ClipEvent> {
    vec![event("end", "", 1.0), event("start", "", 0.0), event("left", "", 0.5), event("right", "", 0.5)]
}

const ALWAYS: Passing = Passing { from: 0.0, by: 0.0, length: 1.0, starts: false, rounds: None };

fn passed(passing: Passing) -> String {
    let events = four();
    let all: Vec<&ClipEvent> = events.iter().collect();
    passing.passes(&all).iter().map(|(_, event)| event.name.as_str()).collect::<Vec<_>>().join(" ")
}

#[test]
fn each_is_passed_once_in_order_forwards_backwards_and_round() {
    let cases = [
        (Passing { by: 0.1, starts: true, ..ALWAYS }, "start"),
        (Passing { by: 0.1, ..ALWAYS }, ""),
        (Passing { from: 0.4, by: 0.1, ..ALWAYS }, "left right"),
        (Passing { from: 0.5, by: 0.1, ..ALWAYS }, ""),
        (Passing { from: 0.9, by: 0.2, ..ALWAYS }, "end start"),
        (Passing { from: 0.9, by: 1.2, ..ALWAYS }, "end start left right end start"),
        (Passing { from: 0.0, by: 3.0, starts: true, ..ALWAYS }, "start left right end start left right end start left right end start"),
        // Played once, and twice.
        (Passing { from: 0.9, by: 0.2, rounds: Some(1), ..ALWAYS }, "end"),
        (Passing { from: 0.2, by: 5.0, rounds: Some(1), ..ALWAYS }, "left right end"),
        (Passing { from: 0.9, by: 5.0, rounds: Some(2), ..ALWAYS }, "end start left right end"),
        (Passing { from: 0.9, by: 0.5, rounds: Some(0), ..ALWAYS }, ""),
        // Backwards.
        (Passing { from: 1.0, by: -0.1, starts: true, ..ALWAYS }, "end"),
        (Passing { from: 0.6, by: -0.1, ..ALWAYS }, "left right"),
        (Passing { from: 0.5, by: -0.1, ..ALWAYS }, ""),
        (Passing { from: 0.1, by: -0.2, ..ALWAYS }, "start end"),
        (Passing { from: 0.1, by: -0.1, ..ALWAYS }, "start"),
        (Passing { from: 0.0, by: -0.1, ..ALWAYS }, "end"),
        (Passing { from: 0.1, by: -1.3, ..ALWAYS }, "start end left right start end"),
        (Passing { from: 0.1, by: -5.0, rounds: Some(1), ..ALWAYS }, "start"),
        // Where Bevy leaves it after more than a round backwards: 0.7.
        (Passing { from: -0.3, by: -0.3, ..ALWAYS }, "left right"),
        // Standing still where it starts, and a clip of a moment.
        (Passing { starts: true, ..ALWAYS }, "start"),
        (Passing { by: 0.1, length: 0.0, starts: true, ..ALWAYS }, "start"),
        (Passing { by: 0.1, length: 0.0, ..ALWAYS }, ""),
    ];
    for (passing, wanted) in cases {
        assert_eq!(passed(passing), wanted, "{passing:?}");
    }
}

/// However it's cut into frames, it's the same as Bevy's own clock goes on.
#[test]
fn every_round_tells_each_once_whatever_the_frames() {
    for (speed, frames) in [(1.0, vec![0.016f32]), (3.7, vec![0.016, 0.25, 0.004]), (-1.0, vec![0.016, 0.1]), (-0.3, vec![0.25, 0.033]), (0.07, vec![0.0069])] {
        let mut told: Vec<String> = Vec::new();
        let (mut at, mut starts, mut rounds) = (if speed > 0.0 { 0.0f32 } else { 1.0 }, true, 0);
        for nth in 0.. {
            let by = frames[nth % frames.len()] * speed;
            told.extend(passed(Passing { from: at, by, starts, ..ALWAYS }).split_whitespace().map(str::to_owned));
            starts = false;
            at += by;
            let turned = if speed > 0.0 { at >= 1.0 } else { at < 0.0 };
            if turned {
                at = if speed > 0.0 { at % 1.0 } else { at + 1.0 };
                rounds += 1;
            }
            if rounds == 5 {
                break;
            }
        }
        for name in ["left", "right"] {
            assert_eq!(told.iter().filter(|told| *told == name).count() as f32, 5.0, "{name} at {speed}: {told:?}");
        }
        let pattern = if speed > 0.0 { ["start", "left", "right", "end"] } else { ["end", "left", "right", "start"] };
        assert!(told.iter().zip(pattern.iter().cycle()).all(|(told, wanted)| told == wanted), "{speed}: {told:?}");
    }
}

#[test]
fn events_whose_clip_is_gone_or_shorter_are_said_and_never_passed() {
    let clips = [ClipFacts { name: "Walk".into(), seconds: 1.0, rate: 30.0 }];
    let events = [event("a", "Walk", 0.5), event("b", "Walk", 1.0005), event("c", "Walk", 1.4), event("d", "walk", 0.0)];
    let trouble = trouble_with_events(&events, &clips);
    assert_eq!(trouble, [None, None, Some(EventTrouble::PastEnd(1.0)), Some(EventTrouble::ClipGone)]);
    assert!(trouble[2].as_ref().unwrap().said(&events[2]).contains("1.40 s of the clip \"Walk\", which is 1.00 s long"));
    assert!(trouble[3].as_ref().unwrap().said(&events[3]).contains("which the file hasn't got"));
    let all: Vec<&ClipEvent> = events[..3].iter().collect();
    let names: Vec<_> = Passing { from: 0.4, by: 0.6, rounds: Some(1), ..ALWAYS }.passes(&all).iter().map(|(_, event)| event.name.clone()).collect();
    assert_eq!(names, ["a", "b"], "one at the old end still is at the end");
}

// ---------------------------------------------------------------------------
// In a game
// ---------------------------------------------------------------------------

#[derive(Resource, Default)]
struct Heard(Vec<String>);

/// Writes down what it's told, from which object, and at which of its own frames.
#[derive(Component, Default, Serialize, Deserialize, ClassFields)]
#[serde(default)]
struct Listener {
    #[serde(skip)]
    frames: u32,
}

impl Actor for Listener {
    fn on_tick(&mut self, _: &mut ActorContext, _: f32) {
        self.frames += 1;
    }

    fn on_event(&mut self, ctx: &mut ActorContext, name: &str, from: Entity) {
        let of = |ctx: &ActorContext, object: Entity| ctx.ecs.get::<Name>(object).map(|name| name.to_string()).unwrap_or_default();
        let (me, from) = (of(ctx, ctx.me()), of(ctx, from));
        ctx.ecs.resource_mut::<Heard>().0.push(if me == from { format!("{me}: {name}") } else { format!("{me}: {name} of {from}") });
    }
}

const FPS: f64 = 64.0;

fn app() -> App {
    let mut app = test_app_with(FPS, (bevy::animation::AnimationPlugin, AnimPlugin));
    app.init_asset::<Gltf>().init_resource::<Heard>().init_resource::<ModelImports>().add_actor::<Listener>();
    app
}

fn heard(app: &mut App) -> Vec<String> {
    std::mem::take(&mut app.world_mut().resource_mut::<Heard>().0)
}

fn data(name: &str, class: bool) -> LevelObjectData {
    let kind = ObjectKind::Model { path: format!("{name}.glb"), animated: true, autoplay: Some("Walk".into()) };
    let data = LevelObjectData::new(name, Transform::IDENTITY, kind);
    if class { data.with_actor(ActorData::new("Listener")) } else { data }
}

/// A model with the clips Walk and Run, a second long each, that starts with Walk: its
/// file isn't there, so its parts are put in here.
fn model(app: &mut App, name: &str, class: bool) -> Entity {
    let object = spawn_object(app.world_mut(), &data(name, class));
    give_clips(app, object);
    object
}

fn give_clips(app: &mut App, object: Entity) {
    let world = app.world_mut();
    let mut graph = AnimationGraph::new();
    let mut clips = std::collections::HashMap::new();
    for name in ["Walk", "Run"] {
        let mut clip = AnimationClip::default();
        clip.set_duration(1.0);
        let clip = world.resource_mut::<Assets<AnimationClip>>().add(clip);
        clips.insert(name.to_owned(), ClipEntry { node: graph.add_clip(clip.clone(), 1.0, graph.root), clip });
    }
    let graph = world.resource_mut::<Assets<AnimationGraph>>().add(graph);
    world.entity_mut(object).insert(AnimationLibrary { graph, clips, player: None });
    world.spawn((Name::new("Armature"), AnimationPlayer::default(), Transform::default(), ChildOf(object)));
}

fn change_player(app: &mut App, object: Entity, change: impl FnOnce(&mut AnimationPlayer)) {
    let player = app.world().get::<AnimationLibrary>(object).unwrap().player.unwrap();
    change(&mut app.world_mut().get_mut::<AnimationPlayer>(player).unwrap());
}

/// The clip it plays.
fn active(app: &mut App, object: Entity, change: impl FnOnce(&mut bevy::animation::ActiveAnimation)) {
    change_player(app, object, |player| change(player.playing_animations_mut().next().unwrap().1));
}

fn frames(app: &mut App, count: u32) {
    (0..count).for_each(|_| app.update());
}

fn give_events(app: &mut App, of: &str, events: &[ClipEvent]) {
    events_changed(app.world_mut(), &format!("{of}.glb"), events);
}

fn steps() -> Vec<ClipEvent> {
    vec![event("start", "Walk", 0.0), event("step", "Walk", 0.5), event("end", "Walk", 1.0), event("run", "Run", 0.25)]
}

/// Two clips played together on the player itself, without one coming in: their events in
/// the order they're come to, whatever clip they're in.
#[test]
fn of_clips_that_play_together_the_first_come_to_is_told_first() {
    let mut app = app();
    let man = model(&mut app, "Man", true);
    give_events(&mut app, "Man", &[event("walk late", "Walk", 0.15), event("run early", "Run", 0.1), event("walk early", "Walk", 0.04), event("run late", "Run", 0.2)]);
    frames(&mut app, 3);
    let player = app.world().get::<AnimationLibrary>(man).unwrap().player.unwrap();
    let nodes: Vec<_> = ["Walk", "Run"].map(|clip| app.world().get::<AnimationLibrary>(man).unwrap().clips[clip].node).into();
    app.world_mut().entity_mut(player).remove::<AnimationTransitions>();
    change_player(&mut app, man, |player| {
        player.stop_all();
        player.start(nodes[0]).set_speed(1.0);
        player.start(nodes[1]).set_speed(2.0);
    });
    frames(&mut app, 2);
    heard(&mut app);
    // From 0, in seconds of the frame: walk early 0.04, run early 0.05, run late 0.1, walk late 0.15.
    // (One frame: Bevy makes a longer one than 0.25 s that.)
    change_player(&mut app, man, |player| {
        player.playing_animations_mut().for_each(|(_, clip)| {
            clip.seek_to(0.0);
        });
    });
    app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(200)));
    frames(&mut app, 1);
    app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::ZERO));
    frames(&mut app, 2);
    assert_eq!(heard(&mut app), ["Man: walk early", "Man: run early", "Man: run late", "Man: walk late"]);
}

/// What the engine shows that isn't an object of the level, a widget's model say, tells
/// nobody, though a class is told of its own model's.
#[test]
fn a_model_that_isnt_the_levels_tells_nothing() {
    let mut app = app();
    let man = model(&mut app, "Man", true);
    app.world_mut().entity_mut(man).insert(crate::shadows::Effect);
    give_events(&mut app, "Man", &steps());
    frames(&mut app, 100);
    assert_eq!(heard(&mut app), [""; 0]);
}

#[test]
fn a_class_is_told_the_events_of_its_models_clip_as_it_plays() {
    let mut app = app();
    let man = model(&mut app, "Man", true);
    give_events(&mut app, "Man", &steps());
    frames(&mut app, 30);
    assert_eq!(heard(&mut app), ["Man: start"], "once, though it's there for several frames of the same clip");
    frames(&mut app, 4);
    assert_eq!(heard(&mut app), ["Man: step"]);
    frames(&mut app, 32);
    assert_eq!(heard(&mut app), ["Man: end", "Man: start"]);
    // Backwards from where it is, round its start.
    active(&mut app, man, |clip| {
        clip.set_speed(-2.0);
    });
    frames(&mut app, 20);
    assert_eq!(heard(&mut app), ["Man: start", "Man: end", "Man: step"]);
    // Ten times as fast, with long frames: more than a round in some.
    active(&mut app, man, |clip| {
        clip.seek_to(0.25).set_speed(10.0);
    });
    app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(200)));
    frames(&mut app, 1);
    app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::ZERO));
    frames(&mut app, 3);
    assert_eq!(heard(&mut app), ["Man: step", "Man: end", "Man: start", "Man: step", "Man: end", "Man: start"]);
    // Changed in the editor while it plays.
    app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f64(1.0 / FPS)));
    give_events(&mut app, "Man", &[event("new", "Walk", 0.3)]);
    active(&mut app, man, |clip| {
        clip.seek_to(0.25).set_speed(1.0);
    });
    frames(&mut app, 10);
    assert_eq!(heard(&mut app), ["Man: new"], "and not what it was put past");
}

#[test]
fn a_pause_a_hold_and_starting_again_tell_nothing_twice() {
    let mut app = app();
    let man = model(&mut app, "Man", true);
    give_events(&mut app, "Man", &steps());
    for hold in [false, true] {
        let still = if hold { set_held } else { set_paused };
        active_at(&mut app, man, 0.5 - 2.0 / FPS as f32);
        heard(&mut app);
        for _ in 0..6 {
            // Each time one frame goes by and then five stand still.
            frames(&mut app, 1);
            still(app.world_mut(), true);
            frames(&mut app, 5);
            still(app.world_mut(), false);
        }
        frames(&mut app, 2);
        assert_eq!(heard(&mut app), ["Man: step"], "hold {hold}");
    }
    // Started while it's paused: told as it goes on, once.
    set_paused(app.world_mut(), true);
    frames(&mut app, 2);
    app.world_mut().entity_mut(man).insert(PlayAnimation { name: "Walk".into(), blend: Duration::ZERO, repeat: false, start: 0.0 });
    frames(&mut app, 5);
    assert_eq!(heard(&mut app), [""; 0]);
    set_paused(app.world_mut(), false);
    frames(&mut app, 100);
    assert_eq!(heard(&mut app), ["Man: start", "Man: step", "Man: end"], "played once, then it stands at its end");
    // Again from the start.
    app.world_mut().entity_mut(man).insert(PlayAnimation { name: "Walk".into(), blend: Duration::ZERO, repeat: false, start: 0.0 });
    frames(&mut app, 10);
    assert_eq!(heard(&mut app), ["Man: start"]);
    change_player(&mut app, man, |player| {
        player.stop_all();
    });
    frames(&mut app, 80);
    assert_eq!(heard(&mut app), [""; 0], "stopped: the rest isn't told");
}

fn active_at(app: &mut App, object: Entity, at: f32) {
    if app.world().get::<AnimationLibrary>(object).unwrap().player.is_none() {
        frames(app, 1);
    }
    active(app, object, |clip| {
        clip.seek_to(at);
    });
}

#[test]
fn of_two_clips_that_blend_the_one_that_comes_in_is_heard() {
    let mut app = app();
    let man = model(&mut app, "Man", true);
    give_events(&mut app, "Man", &[event("step", "Walk", 0.5), event("run", "Run", 0.25)]);
    active_at(&mut app, man, 0.25);
    app.world_mut().entity_mut(man).insert(PlayAnimation { name: "Run".into(), blend: Duration::from_millis(600), repeat: true, start: 0.0 });
    frames(&mut app, 30);
    // Walk went past its step meanwhile, still half there.
    let mut walk = 0;
    change_player(&mut app, man, |player| walk = player.playing_animations().count());
    assert_eq!((heard(&mut app), walk), (vec!["Man: run".to_owned()], 2));
}

/// A model that's a part of something tells that, unless it has a class itself; not what
/// it's only attached to in play.
#[test]
fn whats_told_goes_to_the_object_the_model_is_a_part_of() {
    let mut app = app();
    let spawn = |app: &mut App, name: &str, class: bool| {
        let data = LevelObjectData::new(name, Transform::IDENTITY, ObjectKind::Empty);
        let data = if class { data.with_actor(ActorData::new("Listener")) } else { data };
        spawn_object(app.world_mut(), &data)
    };
    let (monster, inner) = (spawn(&mut app, "Monster", true), spawn(&mut app, "Inner", false));
    let (body, bell, tape) = (model(&mut app, "Body", false), model(&mut app, "Bell", true), model(&mut app, "Tape", false));
    for (child, parent) in [(inner, monster), (body, inner), (bell, monster)] {
        app.world_mut().entity_mut(child).insert(ChildOf(parent));
    }
    for name in ["Body", "Bell", "Tape"] {
        give_events(&mut app, name, &[event("ring", "Walk", 0.1)]);
    }
    frames(&mut app, 1);
    assert!(ActorContext { ecs: app.world_mut(), entity: monster }.transform().attach_to(tape, monster, "", Transform::IDENTITY, AttachRules::SNAP));
    frames(&mut app, 15);
    let mut all = heard(&mut app);
    all.sort();
    assert_eq!(all, ["Bell: ring", "Monster: ring of Body"]);
}

/// The Timeline moves bones itself; a clip it was made from isn't playing.
#[test]
fn a_sequence_tells_none() {
    let mut app = app();
    let man = model(&mut app, "Man", true);
    give_events(&mut app, "Man", &steps());
    frames(&mut app, 5);
    assert_eq!(heard(&mut app), ["Man: start"]);
    change_player(&mut app, man, |player| {
        player.stop_all();
    });
    let mut sequence = Sequence { length: 1.0, ..default() };
    sequence.key_transform("Armature", 0.0, &Transform::IDENTITY);
    sequence.key_transform("Armature", 1.0, &Transform::from_xyz(1.0, 0.0, 0.0));
    app.insert_resource(ActiveSequence { sequence, playing: true, ..default() });
    frames(&mut app, 100);
    assert_eq!(heard(&mut app), [""; 0]);
}

/// While the level is edited its models play too, and nobody is told; as play starts they
/// start again.
#[test]
fn play_starts_each_clip_at_its_start_and_editing_tells_nothing() {
    let mut app = app();
    app.world_mut().resource_mut::<NextState<EngineMode>>().set(EngineMode::Editing);
    app.update();
    let (man, posed) = (model(&mut app, "Man", true), model(&mut app, "Posed", true));
    for name in ["Man", "Posed"] {
        give_events(&mut app, name, &steps());
    }
    frames(&mut app, 40);
    app.world_mut().entity_mut(man).insert(PlayAnimation::looping("Run"));
    change_player(&mut app, posed, |player| {
        player.stop_all();
    });
    frames(&mut app, 40);
    app.world_mut().resource_mut::<NextState<EngineMode>>().set(EngineMode::Playing);
    frames(&mut app, 40);
    assert_eq!(heard(&mut app), ["Man: start", "Man: step"], "the clip it starts with, not the one tried while editing");
}
