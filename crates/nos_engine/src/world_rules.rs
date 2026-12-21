//! The level's rules for the whole world: how strong gravity is, the height
//! below which what falls is out of the level, and how fast the game's time
//! goes. Set in Level Settings > World and saved with the level
//! ([`Level::world`](crate::level::Level::world)); game code changes them
//! while playing (`world.set_gravity`, `world.set_time_scale`), and Stop puts
//! them back. Unreal: `AWorldSettings` (`bGlobalGravitySet`, `GlobalGravityZ`,
//! `KillZ`, `TimeDilation`).
//!
//! What happens to what falls out is its class's
//! ([`Actor::on_fell_out_of_level`](crate::actor::Actor::on_fell_out_of_level));
//! as in Unreal, unless a class says otherwise it's removed (rule 13: putting the
//! player back is the game's).

use avian3d::prelude::Gravity;
use bevy::{prelude::*, time::TimeSystem};
use serde::{Deserialize, Serialize};

use crate::{
    actor::{PlaySet, StopSet},
    character::Character,
    level::LevelObject,
    physics::PhysicsProp,
    EngineMode,
};

pub struct WorldRulesPlugin;

impl Plugin for WorldRulesPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<WorldRules>()
            .add_systems(First, use_time_scale.before(TimeSystem))
            .add_systems(Update, use_gravity.run_if(resource_exists_and_changed::<WorldRules>))
            .add_systems(Update, check_kill_height.in_set(PlaySet::Hits))
            .add_systems(OnEnter(EngineMode::Playing), keep_rules)
            .add_systems(OnExit(EngineMode::Playing), put_rules_back.in_set(StopSet::Cleanup));
    }
}

/// Gravity on Earth, in metres per second each second along the up axis (Y):
/// what falls when the level doesn't set its own. Unreal's default
/// (`UPhysicsSettings::DefaultGravityZ`, -980 cm/s²).
pub const STANDARD_GRAVITY: f32 = -9.81;

/// The slowest and fastest the game's time can go, as Unreal's
/// (`AWorldSettings::MinGlobalTimeDilation`, `MaxGlobalTimeDilation`).
pub const LEAST_TIME_SCALE: f32 = 0.0001;
pub const MOST_TIME_SCALE: f32 = 20.0;

/// Level Settings > World: the level's gravity, kill height and time scale.
/// What's in effect now while playing, also as game code changed it.
#[derive(Resource, Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WorldRules {
    /// The level's own gravity, metres per second each second along the up
    /// axis (below 0 falls down); none is [`STANDARD_GRAVITY`]. Physics objects
    /// fall with it times their own Gravity, characters times their gravity
    /// scale. Unreal: `bGlobalGravitySet`, `GlobalGravityZ`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gravity: Option<f32>,
    /// Characters and physics objects that fall below this height (metres) are
    /// out of the level: their class is told ([`Actor::on_fell_out_of_level`],
    /// removed unless it does something else). None: nothing is, and what falls
    /// off the level falls on (Unreal with `bEnableWorldBoundsChecks` off): the
    /// engine puts nothing back by itself. Unreal: `KillZ` (with
    /// `bEnableWorldBoundsChecks`).
    ///
    /// [`Actor::on_fell_out_of_level`]: crate::actor::Actor::on_fell_out_of_level
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kill_height: Option<f32>,
    /// How fast the game's time goes while playing: 1 as it is, 0.5 half as
    /// fast, 2 twice; from [`LEAST_TIME_SCALE`] to [`MOST_TIME_SCALE`]. Unreal:
    /// `AWorldSettings::TimeDilation`.
    #[serde(skip_serializing_if = "is_one")]
    pub time_scale: f32,
}

fn is_one(value: &f32) -> bool {
    *value == 1.0
}

impl Default for WorldRules {
    fn default() -> Self {
        Self { gravity: None, kill_height: None, time_scale: 1.0 }
    }
}

impl WorldRules {
    /// The gravity in effect: the level's own, else (or if it isn't a number:
    /// a file written by hand) [`STANDARD_GRAVITY`].
    pub fn gravity(&self) -> f32 {
        self.gravity.filter(|g| g.is_finite()).unwrap_or(STANDARD_GRAVITY)
    }

    /// The time scale in effect: the level's own kept within
    /// [`LEAST_TIME_SCALE`] and [`MOST_TIME_SCALE`], 1 if it isn't a number (a
    /// file written by hand can say anything).
    pub fn time_scale_in_use(&self) -> f32 {
        clamp_time_scale(self.time_scale).unwrap_or(1.0)
    }

    /// Nothing set: as a level that doesn't say, written as nothing.
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// Kept within what each can be, as a level is read and opened (a file
    /// written by hand can say anything): the time scale as
    /// [`Self::time_scale_in_use`], a gravity or kill height that isn't a
    /// finite number none. So what Level Settings shows equals what's kept,
    /// and nothing is changed by being shown.
    pub fn cleaned(self) -> Self {
        let finite = |value: Option<f32>| value.filter(|v| v.is_finite());
        Self { gravity: finite(self.gravity), kill_height: finite(self.kill_height), time_scale: self.time_scale_in_use() }
    }
}

/// A time scale kept within [`LEAST_TIME_SCALE`] and [`MOST_TIME_SCALE`];
/// none for what isn't a number.
pub fn clamp_time_scale(scale: f32) -> Option<f32> {
    (!scale.is_nan()).then(|| scale.clamp(LEAST_TIME_SCALE, MOST_TIME_SCALE))
}

/// The rules as play started, put back on Stop. Taken away with the level they
/// belong to (`level::replace_level`): another level opened while playing keeps
/// its own.
#[derive(Resource)]
pub(crate) struct RulesBeforePlay(WorldRules);

fn keep_rules(mut commands: Commands, rules: Option<Res<WorldRules>>) {
    commands.insert_resource(RulesBeforePlay(rules.map(|r| *r).unwrap_or_default()));
}

fn put_rules_back(
    mut commands: Commands,
    before: Option<Res<RulesBeforePlay>>,
    rules: Option<ResMut<WorldRules>>,
    fallen: Query<Entity, With<FellOut>>,
) {
    if let (Some(before), Some(mut rules)) = (before, rules) {
        if *rules != before.0 {
            *rules = before.0;
        }
    }
    commands.remove_resource::<RulesBeforePlay>();
    for e in &fallen {
        commands.entity(e).remove::<FellOut>();
    }
}

/// The game's clock goes at the time scale while playing, as it is otherwise
/// (the editor's own time).
fn use_time_scale(rules: Option<Res<WorldRules>>, mode: Option<Res<State<EngineMode>>>, mut time: ResMut<Time<Virtual>>) {
    let playing = mode.is_some_and(|m| *m.get() == EngineMode::Playing);
    let scale = rules.filter(|_| playing).map_or(1.0, |r| r.time_scale_in_use());
    if time.relative_speed() != scale {
        time.set_relative_speed(scale);
    }
}

/// Physics falls with the level's gravity.
fn use_gravity(rules: Res<WorldRules>, gravity: Option<ResMut<Gravity>>) {
    let want = Vec3::Y * rules.gravity();
    if let Some(mut gravity) = gravity.filter(|g| g.0 != want) {
        gravity.0 = want;
    }
}

/// Fell below the kill height, and was told: told again only once it has
/// been above it.
#[derive(Component)]
pub(crate) struct FellOut;

/// Characters and physics objects below the kill height are out of the level:
/// each is told once as it falls below. What's attached goes where what it's
/// attached to goes. Unreal: `AActor::CheckStillInWorld`.
#[allow(clippy::type_complexity)]
fn check_kill_height(
    world: &mut World,
    movers: &mut QueryState<
        (Entity, &GlobalTransform, Has<FellOut>),
        (With<LevelObject>, Or<(With<Character>, With<PhysicsProp>)>, Without<ChildOf>),
    >,
) {
    let Some(height) = world.get_resource::<WorldRules>().and_then(|r| r.kill_height) else { return };
    let (mut fell, mut back) = (Vec::new(), Vec::new());
    for (e, at, told) in movers.iter(world) {
        match (at.translation().y < height, told) {
            (true, false) => fell.push(e),
            (false, true) => back.push(e),
            _ => {}
        }
    }
    for e in back {
        world.entity_mut(e).remove::<FellOut>();
    }
    for e in fell {
        if crate::actor::fell_out_of_level(world, e) {
            if let Ok(mut e) = world.get_entity_mut(e) {
                e.insert(FellOut);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use serde::{Deserialize, Serialize};

    use super::*;
    use crate::{
        actor::{Actor, ActorAppExt, ActorContext, ActorData, ClassFields},
        level::{spawn_object, LevelObjectData, ObjectKind, Shape},
        testing::{run, solid, stop, test_app, test_app_with},
    };

    fn height(app: &mut App, e: Entity) -> f32 {
        app.world().get::<Transform>(e).unwrap().translation.y
    }

    fn ball(at: Vec3) -> LevelObjectData {
        let mut ball = solid(Shape::Sphere { radius: 0.25 }, Transform::from_translation(at));
        ball.name = "Ball".into();
        ball.physics = Some(PhysicsProp { mass: 10.0, ..default() });
        ball
    }

    fn play_again(app: &mut App) {
        app.world_mut().resource_mut::<NextState<EngineMode>>().set(EngineMode::Playing);
        app.update();
    }

    #[test]
    fn a_level_that_says_nothing_writes_nothing() {
        let text = ron::to_string(&WorldRules::default()).unwrap();
        assert_eq!(text, "()");
        let own = WorldRules { gravity: Some(-3.0), kill_height: Some(-20.0), time_scale: 0.5 };
        let back: WorldRules = ron::from_str(&ron::to_string(&own).unwrap()).unwrap();
        assert_eq!(back, own);
        assert_eq!(WorldRules::default().gravity(), STANDARD_GRAVITY);
        assert_eq!(clamp_time_scale(100.0), Some(MOST_TIME_SCALE));
        assert_eq!(clamp_time_scale(-1.0), Some(LEAST_TIME_SCALE));
        assert_eq!(clamp_time_scale(f32::NAN), None);
    }

    /// A level file written by hand with a time scale below 0 and gravity that
    /// isn't a number: played with the nearest time scale there is, and Earth's
    /// gravity.
    #[test]
    fn a_level_with_a_wrong_time_scale_or_gravity_still_plays() {
        let level = crate::level::Level::from_ron("(name: \"Odd\", world: (time_scale: -1.0, gravity: Some(-3.0)), objects: [])").unwrap();
        assert_eq!(level.world.time_scale, LEAST_TIME_SCALE, "kept within what it can be as it's read");
        // Wrong values that are in effect another way (game code can't set them).
        for (scale, gravity) in [(-1.0, f32::NAN), (f32::INFINITY, f32::INFINITY), (f32::NAN, f32::NEG_INFINITY)] {
            let mut app = test_app(60.0);
            app.insert_resource(WorldRules { time_scale: scale, gravity: Some(gravity), ..level.world });
            let player = spawn_object(app.world_mut(), &LevelObjectData::new("Player", Transform::from_xyz(0.0, 20.0, 0.0), ObjectKind::Player));
            run(&mut app, 0.5);
            let speed = app.world().resource::<Time<Virtual>>().relative_speed();
            let want = if scale.is_nan() { 1.0 } else { clamp_time_scale(scale).unwrap() };
            assert_eq!(speed, want, "{scale}");
            assert_eq!(app.world().resource::<Gravity>().0, Vec3::Y * STANDARD_GRAVITY, "{gravity}");
            let at = height(&mut app, player);
            assert!(at.is_finite(), "{at}");
            // At the slowest time scale it has hardly begun.
            assert!(want < 1.0 || at < 19.0, "falls as on Earth: {at}");
            let mut ctx = ActorContext { ecs: app.world_mut(), entity: player };
            assert_eq!(ctx.world().gravity(), STANDARD_GRAVITY);
            assert_eq!(ctx.world().time_scale(), want);
        }
    }

    /// A level file's World values that aren't numbers, or are out of bounds,
    /// are made good once as it's read and as it's opened, so they equal
    /// themselves from then on (NaN never does: Level Settings would see a
    /// change in every frame).
    #[test]
    fn a_levels_world_values_are_made_good_as_it_loads() {
        let text = "(name: \"Odd\", world: (time_scale: NaN, gravity: Some(inf), kill_height: Some(NaN)), objects: [])";
        let level = crate::level::Level::from_ron(text).unwrap();
        assert_eq!(level.world, WorldRules::default(), "time scale 1, no gravity or kill height of its own");
        let text = "(name: \"Odd\", world: (time_scale: 50.0, gravity: Some(-2.0), kill_height: Some(-inf)), objects: [])";
        let level = crate::level::Level::from_ron(text).unwrap();
        assert_eq!(level.world, WorldRules { gravity: Some(-2.0), kill_height: None, time_scale: MOST_TIME_SCALE });

        // One made in code, opened.
        let mut app = test_app(60.0);
        app.init_resource::<crate::level::CurrentLevel>().init_resource::<crate::bake::BakeCountdown>();
        let mut level = crate::level::Level::empty("Odd");
        level.world = WorldRules { gravity: Some(f32::NAN), kill_height: Some(f32::NAN), time_scale: f32::NAN };
        crate::level::replace_level(app.world_mut(), &level);
        let rules = *app.world().resource::<WorldRules>();
        assert_eq!(rules, WorldRules::default());
        assert_eq!(rules, rules.cleaned(), "stays as it is");
    }

    /// Without a kill height nothing is out of the level: what falls off it
    /// falls on, neither put back nor removed (the engine puts nothing back by
    /// itself, rule 13).
    #[test]
    fn without_a_kill_height_what_falls_off_falls_on() {
        let mut app = app();
        let ball = spawn_object(app.world_mut(), &ball(Vec3::new(0.0, 1.0, 0.0)).with_actor(ActorData::new("Faller")));
        let player = spawn_object(app.world_mut(), &LevelObjectData::new("Player", Transform::from_xyz(4.0, 1.0, 0.0), ObjectKind::Player));
        run(&mut app, 5.0);
        // 5 s of falling: 120 m on Earth, more than twice that for a character.
        for (e, deeper) in [(ball, -100.0), (player, -200.0)] {
            let at = height(&mut app, e);
            assert!(at < deeper, "falls on: {at}");
            assert!(app.world().get::<bevy::ecs::entity_disabling::Disabled>(e).is_none(), "not removed");
        }
        assert_eq!(app.world().get::<Faller>(ball).unwrap().fell, 0, "not told");
    }

    #[test]
    fn things_and_characters_fall_with_the_levels_gravity() {
        // Falling for half a second from 20 m: on Earth 1.23 m, at a tenth of it 0.12 m.
        let fallen = |gravity: Option<f32>| {
            let mut app = test_app(60.0);
            app.world_mut().resource_mut::<WorldRules>().gravity = gravity;
            let ball = spawn_object(app.world_mut(), &ball(Vec3::new(0.0, 20.0, 0.0)));
            let player = spawn_object(app.world_mut(), &LevelObjectData::new("Player", Transform::from_xyz(5.0, 20.0, 0.0), ObjectKind::Player));
            run(&mut app, 0.2);
            let (ball_from, player_from) = (height(&mut app, ball), height(&mut app, player));
            run(&mut app, 0.5);
            (ball_from - height(&mut app, ball), player_from - height(&mut app, player))
        };
        let (ball, player) = fallen(None);
        let (light_ball, light_player) = fallen(Some(STANDARD_GRAVITY / 10.0));
        assert!(ball > 0.5, "{ball}");
        assert!((light_ball / ball - 0.1).abs() < 0.03, "a tenth: {light_ball} of {ball}");
        assert!((light_player / player - 0.1).abs() < 0.03, "a tenth: {light_player} of {player}");
        // Characters fall harder than real, by their gravity scale.
        assert!(player > ball * 1.5, "{player} {ball}");
    }

    /// Counts its ticks and the seconds they're given, and what fell out.
    #[derive(Component, Default, Serialize, Deserialize, ClassFields)]
    #[serde(default)]
    struct Faller {
        #[serde(skip)]
        seconds: f32,
        #[serde(skip)]
        fell: u32,
        /// Put back up as it falls out, instead of being removed.
        lift: bool,
    }

    impl Actor for Faller {
        fn on_tick(&mut self, _ctx: &mut ActorContext, dt: f32) {
            self.seconds += dt;
        }

        fn on_fell_out_of_level(&mut self, ctx: &mut ActorContext) {
            self.fell += 1;
            if self.lift {
                let me = ctx.me();
                ctx.transform().teleport(me, Transform::from_xyz(0.0, 3.0, 0.0), false);
            }
        }
    }

    /// The engine's own: removed.
    #[derive(Component, Default, Serialize, Deserialize, ClassFields)]
    struct Plain {}

    impl Actor for Plain {}

    fn app() -> App {
        test_app_with(60.0, |app: &mut App| {
            app.add_actor::<Faller>().add_actor::<Plain>();
        })
    }

    #[test]
    fn time_goes_at_the_time_scale_while_playing_and_as_it_was_after_stop() {
        let mut app = app();
        let faller = spawn_object(app.world_mut(), &LevelObjectData::new("Faller", Transform::IDENTITY, ObjectKind::Empty).with_actor(ActorData::new("Faller")));
        run(&mut app, 0.1);
        let mut ctx = ActorContext { ecs: app.world_mut(), entity: faller };
        ctx.world().set_time_scale(0.5);
        assert_eq!(ctx.world().time_scale(), 0.5);
        ctx.world().set_time_scale(f32::NAN);
        assert_eq!(ctx.world().time_scale(), 0.5, "not a number: as it was");
        run(&mut app, 0.05);
        let from = app.world().get::<Faller>(faller).unwrap().seconds;
        run(&mut app, 1.0);
        let went = app.world().get::<Faller>(faller).unwrap().seconds - from;
        assert!((went - 0.5).abs() < 0.03, "half of a second: {went}");

        stop(&mut app);
        assert_eq!(app.world().resource::<WorldRules>().time_scale, 1.0, "put back");
        app.update();
        assert_eq!(app.world().resource::<Time<Virtual>>().relative_speed(), 1.0, "the editor's time as ever");

        // The level's own, as play starts.
        app.world_mut().resource_mut::<WorldRules>().time_scale = 2.0;
        play_again(&mut app);
        run(&mut app, 0.1);
        assert_eq!(app.world().resource::<Time<Virtual>>().relative_speed(), 2.0);
        let mut ctx = ActorContext { ecs: app.world_mut(), entity: faller };
        ctx.world().set_gravity(-2.0);
        assert_eq!(ctx.world().gravity(), -2.0);
        stop(&mut app);
        let rules = *app.world().resource::<WorldRules>();
        assert_eq!((rules.time_scale, rules.gravity), (2.0, None), "the level's own, as play started");
        app.update();
        assert_eq!(app.world().resource::<Time<Virtual>>().relative_speed(), 1.0);
    }

    #[test]
    fn what_falls_below_the_kill_height_is_told_once_and_else_removed() {
        let mut app = app();
        app.world_mut().resource_mut::<WorldRules>().kill_height = Some(-5.0);
        // No floor under these: they fall.
        let lifted = ball(Vec3::new(0.0, 1.0, 0.0)).with_actor(ActorData::new("Faller"));
        let mut lifted = lifted;
        lifted.actor.as_mut().unwrap().set("lift", "true").unwrap();
        let lifted = spawn_object(app.world_mut(), &lifted);
        let told = spawn_object(app.world_mut(), &ball(Vec3::new(3.0, 1.0, 0.0)).with_actor(ActorData::new("Faller")));
        let plain = spawn_object(app.world_mut(), &ball(Vec3::new(6.0, 1.0, 0.0)).with_actor(ActorData::new("Plain")));
        let classless = spawn_object(app.world_mut(), &ball(Vec3::new(9.0, 1.0, 0.0)));
        let player = spawn_object(app.world_mut(), &LevelObjectData::new("Player", Transform::from_xyz(12.0, 1.0, 0.0), ObjectKind::Player));
        // On a floor, and a thing that doesn't move far below: never.
        spawn_object(app.world_mut(), &solid(Shape::Cuboid { size: [2.0, 0.2, 2.0] }, Transform::from_xyz(-6.0, -0.1, 0.0)));
        let standing = spawn_object(app.world_mut(), &ball(Vec3::new(-6.0, 0.3, 0.0)));
        let deep = spawn_object(app.world_mut(), &solid(Shape::Cuboid { size: [1.0; 3] }, Transform::from_xyz(0.0, -50.0, 0.0)));
        run(&mut app, 3.5);

        let gone = |app: &App, e: Entity| app.world().get_entity(e).is_err() || app.world().get::<bevy::ecs::entity_disabling::Disabled>(e).is_some();
        let fell = |app: &App, e: Entity| app.world().get::<Faller>(e).map_or(0, |f| f.fell);
        // Put back up each time it fell out: told as often.
        assert!(fell(&app, lifted) >= 2, "{}", fell(&app, lifted));
        assert!(!gone(&app, lifted));
        // Its class did nothing else: told once, never removed.
        assert_eq!(fell(&app, told), 1);
        assert!(!gone(&app, told));
        // The engine's own for a class that doesn't say, and without a class.
        assert!(gone(&app, plain) && gone(&app, classless) && gone(&app, player));
        assert!(!gone(&app, standing) && !gone(&app, deep));

        // All back on Stop, and none marked as out.
        stop(&mut app);
        assert!(!gone(&app, plain) && !gone(&app, classless) && !gone(&app, player));
        assert_eq!(app.world_mut().query::<&FellOut>().iter(app.world()).count(), 0);
    }
}
