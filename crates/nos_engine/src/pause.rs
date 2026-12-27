//! Pausing the game: the world stands still while a menu is open. Asked for by
//! game code (`world.set_paused`), from the next frame, until it's asked off or
//! play stops. Unreal: `UGameplayStatics::SetGamePaused`, `UWorld::IsPaused`.
//!
//! While paused the game's time stands still ([`Time`], the engine's clock in
//! every system that moves something), and with it physics, characters,
//! animations, particles, wind, videos and sounds, but those of a sound group that
//! plays while paused ([`ProjectSoundGroup`](crate::project::ProjectSoundGroup)).
//! Classes get no `on_tick`,
//! but for those that ask to
//! ([`Actor::TICKS_WHEN_PAUSED`](crate::actor::Actor::TICKS_WHEN_PAUSED)), and
//! timers and routines wait. Widgets on the screen go on (their clicks,
//! animations and text boxes), so a menu works, while the animations of those in
//! the world (on a panel or a placed camera's picture) stand still with it, as
//! Unreal's widget components do; events still arrive, and objects spawned
//! begin, as function calls and `SpawnActor` do in Unreal.
//!
//! Apart from that, the editor can hold the whole game still to look at it
//! ([`set_held`], its Pause), and let one frame by at a time ([`step_frame`]).
//! Then nothing of the game runs, not even what goes on in its own pause, and
//! the game isn't told: [`is_paused`] is only about its own. A frame is paused
//! while either is there. Unreal: `UWorld::bDebugPauseExecution` beside
//! `AWorldSettings`' pauser.

use bevy::{ecs::system::SystemParam, prelude::*, time::TimeSystem};

use crate::{actor::StopSet, EngineMode};

pub struct PausePlugin;

impl Plugin for PausePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<GamePause>()
            .add_systems(First, start_frame.before(TimeSystem))
            .add_systems(OnExit(EngineMode::Playing), end_pause.in_set(StopSet::Cleanup))
            .add_systems(crate::level::opening::LevelClosedInPlay, end_game_pause);
    }
}

/// Whether the game is paused.
#[derive(Resource, Default, Debug)]
pub struct GamePause {
    /// What game code asked for last.
    asked: bool,
    /// Held by the editor, whatever the game asked for.
    hold: bool,
    /// Held, but the next frame goes by.
    step: bool,
    /// This frame is paused, by the game or held: what was asked for as it
    /// started, so every system of a frame agrees.
    now: bool,
    /// This frame is held.
    held_now: bool,
}

impl GamePause {
    /// Whether the game is held, as [`set_held`] last said.
    pub fn is_held(&self) -> bool {
        self.hold
    }

    /// Whether this frame isn't held.
    pub(crate) fn runs_this_frame(&self) -> bool {
        !self.held_now
    }

    /// Whether game code has paused the game, as [`set_paused`] last said.
    pub fn is_paused(&self) -> bool {
        self.asked
    }
}

fn is_playing(world: &World) -> bool {
    world.get_resource::<State<EngineMode>>().is_some_and(|s| *s.get() == EngineMode::Playing)
}

/// Pauses the game or lets it go on, from the next frame; only while playing.
pub fn set_paused(world: &mut World, paused: bool) {
    if is_playing(world) {
        world.get_resource_or_init::<GamePause>().asked = paused;
    }
}

/// Whether game code has paused the game: what [`set_paused`] said last.
pub fn is_paused(world: &World) -> bool {
    world.get_resource::<GamePause>().is_some_and(|p| p.asked)
}

/// Holds the whole game still from the next frame, to look at it, or lets it go
/// on; only while playing, and over when play stops. For tools around the game
/// (the editor's Pause), not for the game: nothing of it runs while held, no
/// class's `on_tick` at all, no event, widget or input action, and its own
/// [`is_paused`] stays what it was. Unreal: `UWorld::bDebugPauseExecution`.
pub fn set_held(world: &mut World, held: bool) {
    if is_playing(world) {
        let mut pause = world.get_resource_or_init::<GamePause>();
        (pause.hold, pause.step) = (held, false);
    }
}

/// Whether the game is held: what [`set_held`] said last.
pub fn is_held(world: &World) -> bool {
    world.get_resource::<GamePause>().is_some_and(|p| p.hold)
}

/// Lets one frame of a held game go by, the next one, then holds it again; in a
/// game that's paused by itself too, a frame of that pause. Nothing if it isn't
/// held. Unreal: `UWorld::bDebugFrameStepExecution`.
pub fn step_frame(world: &mut World) {
    if let Some(mut pause) = world.get_resource_mut::<GamePause>().filter(|p| p.hold) {
        pause.step = true;
    }
}

/// Whether this frame is paused, by the game or held, for code with the whole world.
pub(crate) fn frame_paused(world: &World) -> bool {
    world.get_resource::<GamePause>().is_some_and(|p| p.now)
}

/// A run condition: this frame isn't paused, nor held.
pub fn not_paused(pause: Option<Res<GamePause>>) -> bool {
    !pause.is_some_and(|p| p.now)
}

/// A run condition: this frame isn't held ([`set_held`]), for what goes on while
/// the game is paused.
pub fn not_held(pause: Option<Res<GamePause>>) -> bool {
    !pause.is_some_and(|p| p.held_now)
}

/// The seconds since the last frame, also while paused, for what goes on then
/// (`Time` gives 0): no more than the game's time ever moves on in one frame.
/// 0 in a frame that's held.
pub(crate) fn frame_seconds(world: &World) -> f32 {
    if world.get_resource::<GamePause>().is_some_and(|p| p.now && !p.held_now) {
        paused_seconds(world.resource::<Time<Real>>(), world.resource::<Time<Virtual>>())
    } else {
        world.resource::<Time>().delta_secs()
    }
}

fn paused_seconds(real: &Time<Real>, game: &Time<Virtual>) -> f32 {
    real.delta().min(game.max_delta()).as_secs_f32()
}

/// [`frame_seconds`] for a system.
#[derive(SystemParam)]
pub(crate) struct FrameClock<'w> {
    time: Res<'w, Time>,
    real: Res<'w, Time<Real>>,
    game: Res<'w, Time<Virtual>>,
    pause: Option<Res<'w, GamePause>>,
}

impl FrameClock<'_> {
    pub fn seconds(&self) -> f32 {
        if self.pause.as_ref().is_some_and(|p| p.now && !p.held_now) {
            paused_seconds(&self.real, &self.game)
        } else {
            self.game_seconds()
        }
    }

    /// Whether this frame is paused, by the game or held.
    pub fn is_paused(&self) -> bool {
        self.pause.as_ref().is_some_and(|p| p.now)
    }

    /// Whether this frame is held ([`set_held`]).
    pub fn is_held(&self) -> bool {
        self.pause.as_ref().is_some_and(|p| p.held_now)
    }

    /// The game's own seconds: 0 while it's paused.
    pub fn game_seconds(&self) -> f32 {
        self.time.delta_secs()
    }
}

/// As a frame starts, before its time is worked out.
fn start_frame(mut pause: ResMut<GamePause>, mut time: ResMut<Time<Virtual>>) {
    let held = pause.hold && !pause.step;
    let now = held || pause.asked;
    if (pause.now, pause.held_now, pause.step) == (now, held, false) {
        return;
    }
    (pause.step, pause.held_now) = (false, held);
    if pause.now == now {
        return;
    }
    pause.now = now;
    if now {
        time.pause();
    } else {
        time.unpause();
    }
}

/// Stop ends a pause and a hold: the editor's time goes on.
/// Another level opened while playing: the game's pause is over (the editor's hold
/// stays).
fn end_game_pause(mut pause: ResMut<GamePause>) {
    pause.asked = false;
}

fn end_pause(mut pause: ResMut<GamePause>, mut time: ResMut<Time<Virtual>>) {
    *pause = GamePause::default();
    time.unpause();
}

#[cfg(test)]
mod tests {
    use bevy::input::ButtonState;
    use serde::{Deserialize, Serialize};

    use super::*;
    use crate::{
        actor::{send_event, Actor, ActorAppExt, ActorContext, ActorData, ClassFields, Routine},
        character::Character,
        level::{spawn_object, LevelObjectData, ObjectKind, Shape},
        physics::PhysicsProp,
        testing::{floor, key, run, solid, stop, test_app},
    };

    /// Counts what reaches it: a class of the game, which a pause stops.
    #[derive(Component, Default, Serialize, Deserialize, ClassFields)]
    #[serde(default)]
    struct Worker {
        #[serde(skip)]
        begun: u32,
        #[serde(skip)]
        ticks: u32,
        #[serde(skip)]
        beats: u32,
        #[serde(skip)]
        soon: u32,
        #[serde(skip)]
        steps: u32,
        #[serde(skip)]
        events: u32,
        /// The actions "Run" and "Jump" it saw start and complete.
        #[serde(skip)]
        seen: Vec<String>,
        /// What it read of "Run" in an event.
        #[serde(skip)]
        run_in_event: bool,
    }

    impl Actor for Worker {
        fn on_begin(&mut self, ctx: &mut ActorContext) {
            self.begun += 1;
            ctx.timers().every(0.1, Worker::beat);
            ctx.routines().start(Routine::new().wait(0.5).then(Worker::step).wait_until(Worker::ready).then(Worker::step));
        }
        fn on_tick(&mut self, ctx: &mut ActorContext, _dt: f32) {
            self.ticks += 1;
            read_actions(ctx, &mut self.seen);
        }
        fn on_event(&mut self, ctx: &mut ActorContext, _name: &str, _from: Entity) {
            self.events += 1;
            self.run_in_event = ctx.input().is_action_down("Run");
            ctx.timers().after(0.0, Worker::called_soon);
        }
    }

    impl Worker {
        fn beat(&mut self, _: &mut ActorContext) {
            self.beats += 1;
        }
        fn called_soon(&mut self, _: &mut ActorContext) {
            self.soon += 1;
        }
        fn step(&mut self, _: &mut ActorContext) {
            self.steps += 1;
        }
        fn ready(&mut self, _: &mut ActorContext) -> bool {
            true
        }
    }

    fn read_actions(ctx: &mut ActorContext, seen: &mut Vec<String>) {
        for action in ["Run", "Jump"] {
            if ctx.input().action_started(action) {
                seen.push(format!("{action} started"));
            }
            if ctx.input().action_completed(action) {
                seen.push(format!("{action} completed"));
            }
        }
    }

    /// A menu's class: goes on while paused.
    #[derive(Component, Default, Serialize, Deserialize, ClassFields)]
    #[serde(default)]
    struct Menu {
        #[serde(skip)]
        ticks: u32,
        #[serde(skip)]
        seconds: f32,
        #[serde(skip)]
        beats: u32,
        #[serde(skip)]
        seen: Vec<String>,
    }

    impl Actor for Menu {
        const TICKS_WHEN_PAUSED: bool = true;

        fn on_begin(&mut self, ctx: &mut ActorContext) {
            ctx.timers().every(0.1, Menu::beat);
            for (action, key) in [("Run", KeyCode::ShiftLeft), ("Jump", KeyCode::Space)] {
                ctx.input().bind_key("Test", action, key, Vec3::X);
            }
            ctx.input().add_context("Test", 0, true);
        }
        fn on_tick(&mut self, ctx: &mut ActorContext, dt: f32) {
            assert_eq!(dt, ctx.world().delta_seconds());
            self.ticks += 1;
            self.seconds += dt;
            read_actions(ctx, &mut self.seen);
        }
    }

    impl Menu {
        fn beat(&mut self, _: &mut ActorContext) {
            self.beats += 1;
        }
    }

    fn of_class(class: &str) -> LevelObjectData {
        LevelObjectData::new(class, Transform::IDENTITY, ObjectKind::Empty).with_actor(ActorData::new(class))
    }

    fn app() -> (App, Entity, Entity) {
        let mut app = test_app(60.0);
        app.add_actor::<Worker>().add_actor::<Menu>();
        let menu = spawn_object(app.world_mut(), &of_class("Menu"));
        let worker = spawn_object(app.world_mut(), &of_class("Worker"));
        (app, worker, menu)
    }

    /// As game code says it.
    fn pause(app: &mut App, by: Entity, paused: bool) {
        let mut ctx = ActorContext { ecs: app.world_mut(), entity: by };
        ctx.world().set_paused(paused);
        assert_eq!(ctx.world().is_paused(), paused, "said at once");
    }

    fn now(app: &mut App, by: Entity) -> f32 {
        ActorContext { ecs: app.world_mut(), entity: by }.world().time_seconds()
    }

    #[test]
    fn a_paused_game_stands_still_but_for_classes_that_tick_then() {
        let (mut app, worker, menu) = app();
        let counts = |app: &App| {
            let w = app.world().get::<Worker>(worker).unwrap();
            (w.ticks, w.beats, w.steps)
        };
        run(&mut app, 0.3);
        let (before, at) = (counts(&app), now(&mut app, menu));
        assert!(before.0 > 10 && before.1 >= 2 && before.2 == 0, "{before:?}");
        let (ticks, beats, seconds) = {
            let m = app.world().get::<Menu>(menu).unwrap();
            (m.ticks, m.beats, m.seconds)
        };

        pause(&mut app, menu, true);
        run(&mut app, 1.0);
        assert_eq!(counts(&app), before, "no on_tick, timer or routine");
        assert_eq!(now(&mut app, menu), at, "the game's time stands still");
        let m = app.world().get::<Menu>(menu).unwrap();
        assert_eq!((m.ticks, m.beats), (ticks + 60, beats), "its on_tick goes on, its timers wait");
        assert!((m.seconds - seconds - 1.0).abs() < 0.01, "with the seconds that passed: {}", m.seconds - seconds);

        pause(&mut app, menu, false);
        run(&mut app, 0.5);
        let after = counts(&app);
        assert_eq!(after.0, before.0 + 30);
        assert!((4..=6).contains(&(after.1 - before.1)), "timers from where they were: {after:?}");
        assert_eq!(after.2, 2, "and the routine");
        assert!((now(&mut app, menu) - at - 0.5).abs() < 0.02);
    }

    #[test]
    fn events_and_new_objects_come_while_paused_but_not_their_timers() {
        let (mut app, worker, menu) = app();
        run(&mut app, 0.1);
        pause(&mut app, menu, true);
        run(&mut app, 0.1);
        send_event(app.world_mut(), worker, "poke");
        let made = ActorContext { ecs: app.world_mut(), entity: menu }.world().spawn(&of_class("Worker")).unwrap();
        run(&mut app, 0.2);
        let w = app.world().get::<Worker>(worker).unwrap();
        assert_eq!((w.events, w.soon), (1, 0), "told at once; the timer it set for the next frame waits");
        let new = app.world().get::<Worker>(made).unwrap();
        assert_eq!((new.begun, new.ticks), (1, 0));
        pause(&mut app, menu, false);
        run(&mut app, 0.1);
        assert_eq!(app.world().get::<Worker>(worker).unwrap().soon, 1);
        assert!(app.world().get::<Worker>(made).unwrap().ticks > 0);
    }

    #[test]
    fn physics_and_characters_hang_where_they_were() {
        let mut app = test_app(60.0);
        spawn_object(app.world_mut(), &floor());
        let mut crate_ = solid(Shape::Cuboid { size: [1.0; 3] }, Transform::from_xyz(0.0, 12.0, 0.0));
        crate_.physics = Some(PhysicsProp::default());
        let crate_ = spawn_object(app.world_mut(), &crate_);
        let walker = app.world_mut().spawn((Character::default(), Transform::from_xyz(3.0, 12.0, 0.0))).id();
        let heights = |app: &App| [crate_, walker].map(|e| app.world().get::<Transform>(e).unwrap().translation.y);
        run(&mut app, 0.7);
        let before = heights(&app);
        assert!(before.iter().all(|y| *y < 11.9), "falling: {before:?}");
        pause(&mut app, walker, true);
        app.update();
        let held = heights(&app);
        run(&mut app, 1.0);
        assert_eq!(heights(&app), held);
        pause(&mut app, walker, false);
        run(&mut app, 0.2);
        let after = heights(&app);
        assert!(after[0] < held[0] - 0.5 && after[1] < held[1] - 0.5, "as fast as before: {held:?} {after:?}");
    }

    #[test]
    fn a_key_let_go_of_while_paused_goes_up_once_the_game_goes_on() {
        let (mut app, worker, menu) = app();
        run(&mut app, 0.1);
        key(&mut app, KeyCode::ShiftLeft, ButtonState::Pressed);
        run(&mut app, 0.1);
        pause(&mut app, menu, true);
        run(&mut app, 0.1);
        send_event(app.world_mut(), worker, "read");
        key(&mut app, KeyCode::ShiftLeft, ButtonState::Released);
        // Pressed and let go of within the pause: only the menu sees it.
        key(&mut app, KeyCode::Space, ButtonState::Pressed);
        run(&mut app, 0.1);
        key(&mut app, KeyCode::Space, ButtonState::Released);
        run(&mut app, 0.1);
        let seen = |app: &App| app.world().get::<Worker>(worker).unwrap().seen.clone();
        assert_eq!(seen(&app), ["Run started"]);
        assert!(!app.world().get::<Worker>(worker).unwrap().run_in_event, "no action does anything for it");
        let all = ["Run started", "Run completed", "Jump started", "Jump completed"];
        assert_eq!(app.world().get::<Menu>(menu).unwrap().seen, all);

        pause(&mut app, menu, false);
        run(&mut app, 0.1);
        assert_eq!(seen(&app), ["Run started", "Run completed"], "so it doesn't run on");
        assert_eq!(app.world().get::<Menu>(menu).unwrap().seen, all, "told once each");
    }

    #[test]
    fn a_key_pressed_while_paused_and_still_held_goes_down_once_the_game_goes_on() {
        for let_go in [false, true] {
            let (mut app, worker, menu) = app();
            run(&mut app, 0.1);
            pause(&mut app, menu, true);
            run(&mut app, 0.1);
            key(&mut app, KeyCode::Space, ButtonState::Pressed);
            run(&mut app, 0.1);
            let seen = |app: &App| app.world().get::<Worker>(worker).unwrap().seen.clone();
            assert!(seen(&app).is_empty());
            if let_go {
                ActorContext { ecs: app.world_mut(), entity: menu }.input().release_held_keys();
            }
            pause(&mut app, menu, false);
            run(&mut app, 0.1);
            if let_go {
                assert!(seen(&app).is_empty(), "up until it's pressed again: {:?}", seen(&app));
                key(&mut app, KeyCode::Space, ButtonState::Released);
                app.update();
                key(&mut app, KeyCode::Space, ButtonState::Pressed);
                run(&mut app, 0.1);
            }
            assert_eq!(seen(&app), ["Jump started"]);
        }
    }

    #[test]
    fn held_by_the_editor_nothing_of_the_game_runs_and_it_isnt_told() {
        let (mut app, worker, menu) = app();
        run(&mut app, 0.3);
        // Every count of the classes, the menu's that ticks in a pause too.
        let counts = |app: &App| {
            let (w, m) = (app.world().get::<Worker>(worker).unwrap(), app.world().get::<Menu>(menu).unwrap());
            (w.ticks, w.beats, w.events, w.begun, m.ticks, m.beats, w.seen.len() + m.seen.len())
        };
        let (before, at) = (counts(&app), now(&mut app, menu));
        set_held(app.world_mut(), true);
        assert!(is_held(app.world()), "said at once");
        send_event(app.world_mut(), worker, "poke");
        key(&mut app, KeyCode::Space, ButtonState::Pressed);
        run(&mut app, 0.5);
        assert_eq!((counts(&app), now(&mut app, menu)), (before, at));
        assert!(!is_paused(app.world()) && frame_paused(app.world()), "only its own pause is the game's to know");

        // The game goes on: what was sent arrives, the key held goes down.
        set_held(app.world_mut(), false);
        app.update();
        let after = counts(&app);
        assert_eq!((after.0, after.2, after.4), (before.0 + 1, 1, before.4 + 1));
        assert_eq!(app.world().get::<Worker>(worker).unwrap().seen, ["Jump started"]);
        assert!(!frame_paused(app.world()));
    }

    #[test]
    fn a_held_game_goes_on_a_frame_at_a_time() {
        let (mut app, worker, menu) = app();
        run(&mut app, 0.1);
        let ticks = |app: &App| (app.world().get::<Worker>(worker).unwrap().ticks, app.world().get::<Menu>(menu).unwrap().ticks);
        let first = ticks(&app);
        step_frame(app.world_mut());
        app.update();
        assert_eq!(ticks(&app), (first.0 + 1, first.1 + 1), "not held, a frame as ever");
        set_held(app.world_mut(), true);
        run(&mut app, 0.1);
        let (before, at) = (ticks(&app), now(&mut app, menu));
        assert_eq!(before.0, first.0 + 1);
        for done in 1..=3 {
            step_frame(app.world_mut());
            run(&mut app, 0.1);
            assert_eq!(ticks(&app), (before.0 + done, before.1 + done), "one frame each");
        }
        assert!((now(&mut app, menu) - at - 3.0 / 60.0).abs() < 1e-4, "of a frame's seconds");

        // Paused by itself too: a step is a frame of that pause, and letting the
        // game go on leaves it paused.
        pause(&mut app, menu, true);
        step_frame(app.world_mut());
        run(&mut app, 0.1);
        assert_eq!(ticks(&app), (before.0 + 3, before.1 + 4), "its menu ticks");
        set_held(app.world_mut(), false);
        run(&mut app, 0.1);
        assert!(is_paused(app.world()) && ticks(&app) == (before.0 + 3, before.1 + 10), "{:?}", ticks(&app));
        pause(&mut app, menu, false);
        run(&mut app, 0.1);
        assert_eq!(ticks(&app).0, before.0 + 9);
    }

    #[test]
    fn stop_ends_a_hold_and_only_a_game_playing_is_held() {
        let (mut app, _, _) = app();
        set_held(app.world_mut(), true);
        run(&mut app, 0.1);
        step_frame(app.world_mut());
        stop(&mut app);
        app.update();
        assert!(!is_held(app.world()) && !frame_paused(app.world()));
        assert!(app.world().resource::<Time>().delta_secs() > 0.0, "the editor's time goes on");
        set_held(app.world_mut(), true);
        assert!(!is_held(app.world()), "only while playing");
    }

    #[test]
    fn stop_ends_a_pause_and_the_editor_has_none() {
        let (mut app, _, menu) = app();
        run(&mut app, 0.1);
        pause(&mut app, menu, true);
        run(&mut app, 0.1);
        stop(&mut app);
        assert!(!is_paused(app.world()) && !frame_paused(app.world()));
        app.update();
        assert!(app.world().resource::<Time>().delta_secs() > 0.0, "the editor's time goes on");
        set_paused(app.world_mut(), true);
        app.update();
        assert!(!is_paused(app.world()) && !frame_paused(app.world()), "only while playing");
        app.world_mut().resource_mut::<NextState<EngineMode>>().set(EngineMode::Playing);
        run(&mut app, 0.1);
        assert!(app.world().get::<Menu>(menu).unwrap().beats == 0 && now(&mut app, menu) > 0.05, "played again, it goes");
    }
}
