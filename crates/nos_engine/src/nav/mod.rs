//! Sending characters to a place or an object, like Unreal's AI moves
//! (`AAIController::MoveToLocation` / `MoveToActor`, carried out by its path
//! following), and asking the level's navigation mesh for ways across it, like
//! Unreal's `UNavigationSystemV1`. Game code asks with `nav.move_to` (see
//! [`crate::actor::group::NavGroup`]) and hears how it ended in `on_move_done`.
//!
//! A level with Navigation Bounds has a navigation mesh ([`build`], [`mesh`],
//! kept beside the level by the editor: [`saved`]; built again where it isn't up
//! to date before a game is exported: [`build_levels`]):
//! a move there follows the shortest path across it, round what's in the way, and
//! fails if there's none. Without bounds a move goes straight at its goal. Each
//! frame the move adds its input to the character's [`Pawn`], as Unreal's path
//! following does through the movement component, so it works with whatever else
//! moves the character.
//!
//! What a way goes through ([`links`]): objects set as a Navigation Link, as a door;
//! a move coming to one tells its class (`on_move_reached_link`), which may pause
//! it while it opens it.

pub mod build;
pub mod build_levels;
pub mod editing;
pub mod links;
pub mod mesh;
pub mod saved;

use bevy::{ecs::entity_disabling::Disabled, prelude::*};

pub use build::{Navigation, NavigationBounds, ProjectNavigation};
pub use editing::UpdateNavigationWhileEditing;
pub use links::{NavigationLink, LINK_AHEAD};
pub use mesh::{NavMesh, DEFAULT_EXTENT};
pub use saved::{level_of_navigation_file, navigation_file, NAVMESH_EXTENSION};

use crate::{
    actor::{call_actor, Call, PlaySet, StopSet},
    character::{move_characters, Character, CharacterMotion, Pawn},
    physics::CollisionReady,
    teleport::ObjectHeld,
    EngineMode,
};

pub struct NavPlugin;

impl Plugin for NavPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Navigation>()
            .init_resource::<NavRandom>()
            .add_systems(
                Update,
                (build::build_navigation, follow_moves).chain().in_set(PlaySet::Movement).before(move_characters),
            )
            .add_systems(
                Update,
                (
                    editing::notice_changes.before(build::build_navigation),
                    editing::update_while_editing.after(editing::notice_changes).run_if(in_state(EngineMode::Editing)),
                    build_levels::build_levels_navigation
                        .after(editing::update_while_editing)
                        .run_if(resource_exists::<build_levels::LevelsNavigationBuild>),
                ),
            )
            .add_systems(OnEnter(EngineMode::Playing), editing::start_play)
            .add_systems(PreUpdate, saved::read_as_level_opens.after(crate::level::LevelCommandSet))
            .add_systems(
                OnExit(EngineMode::Playing),
                (forget_moves, build::forget_navigation, forget_random).in_set(StopSet::Cleanup),
            );
    }
}

/// What `nav.move_to` gives back. Unreal: `EPathFollowingRequestResult`
/// (`Failed`, `AlreadyAtGoal`, `RequestSuccessful`), in the same order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u32)]
pub enum MoveResult {
    /// It can't go: it isn't a character, the goal isn't there, or (on a level
    /// with a navigation mesh) it or its goal is off the mesh, or there's no way.
    Failed = 0,
    /// It's already there; nothing to do. `on_move_done(Arrived)` still comes.
    AtGoal = 1,
    /// It's on its way; `on_move_done` says how it ended.
    Done = 2,
}

/// How a move ended, given to `on_move_done`. Unreal: `EPathFollowingResult`
/// (`Success`, `Blocked`, `Aborted`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u32)]
pub enum MoveEnd {
    /// Within the distance asked for.
    Arrived = 0,
    /// Something in the way: it moved less than [`BLOCKED_DISTANCE`] in
    /// [`BLOCKED_SECONDS`]; or no way was found once the level's mesh was
    /// built, or after the object it goes to moved.
    Blocked = 1,
    /// `nav.stop()`, or the object it went to was removed.
    Stopped = 2,
}

impl MoveEnd {
    /// From its number in the C API; `None` if it isn't one.
    pub fn from_index(index: u32) -> Option<Self> {
        [Self::Arrived, Self::Blocked, Self::Stopped].get(index as usize).copied()
    }
}

/// Whether a character's move is under way, and how, as `nav.move_status` gives it.
/// Unreal: `EPathFollowingStatus` (`Idle`, `Waiting`, `Paused`, `Moving`), in the
/// same order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u32)]
pub enum MoveStatus {
    /// No move under way.
    Idle = 0,
    /// On its way, waiting for the level's navigation mesh to be built.
    Waiting = 1,
    /// Paused by `nav.pause` until `nav.resume`.
    Paused = 2,
    /// On its way.
    Moving = 3,
}

/// A move ends `Blocked` when it moved less than [`BLOCKED_DISTANCE`] in this
/// many seconds. (Unreal's path following samples where it is the same way.)
pub const BLOCKED_SECONDS: f32 = 1.0;
/// Metres; see [`BLOCKED_SECONDS`].
pub const BLOCKED_DISTANCE: f32 = 0.1;
/// A move to an object finds its way again once the object is this many metres
/// from where it was when the way was found (Unreal re-paths as its goal moves).
pub const REPATH_DISTANCE: f32 = 0.5;
/// Arriving counts this much nearer than asked, so a move to exactly a point
/// still ends.
const SLACK: f32 = 0.01;
/// A corner of a path counts as passed this near it across, or nearer than a
/// frame's step.
const CORNER_REACHED: f32 = 0.1;

/// Where a move goes.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Goal {
    Place(Vec3),
    /// Followed as it moves, like Unreal's `MoveToActor`.
    Object(Entity),
}

/// How a move gets there.
#[derive(Clone, Debug, PartialEq)]
enum Route {
    /// Straight at it: the level has no navigation mesh.
    Straight,
    /// The level's mesh is still being built: the way is found once it is.
    Waiting,
    /// By a path across the mesh.
    Path {
        /// The corners still to pass, the last the goal on the mesh.
        corners: Vec<Vec3>,
        /// Where the goal was when the way was found.
        found_for: Vec3,
    },
}

/// A move under way (Unreal: the path following component's current request).
#[derive(Component, Clone, Debug)]
struct Moving {
    goal: Goal,
    within: f32,
    route: Route,
    /// For telling when it's blocked: where it was, and how long it has
    /// been trying since.
    checked_at: Vec3,
    trying_for: f32,
    /// `nav.pause()`: it stands, until `nav.resume()`.
    paused: bool,
    /// The links it has told its class it came to (`on_move_reached_link`), so it
    /// tells each once.
    links_reached: Vec<Entity>,
}

/// An ending to report in `on_move_done` this frame, unless a new move starts
/// first: from `nav.stop()`, or a move that was already at its goal.
#[derive(Component, Clone, Copy, Debug)]
struct MoveEnding(MoveEnd);

/// The state of `nav.random_point`'s random numbers, the same each play.
#[derive(Resource, Default)]
struct NavRandom(u32);

/// Starts a move of `me`; a move under way is replaced without an
/// `on_move_done` (Unreal calls it with `Aborted` first; here the event would
/// only come after the new move had begun, and be taken for its end).
fn request(world: &mut World, me: Entity, goal: Goal, within: f32) -> MoveResult {
    let Some(character) = world.get::<Character>(me) else {
        return MoveResult::Failed;
    };
    let height = character.height;
    let (Some(target), Some(at)) = (goal_location(world, goal), world.get::<Transform>(me).map(|t| t.translation))
    else {
        return MoveResult::Failed;
    };
    if !target.is_finite() || within.is_nan() {
        return MoveResult::Failed;
    }
    let within = within.max(0.0);
    let route = match route_now(world, at, target) {
        Some(route) => route,
        None => return MoveResult::Failed,
    };
    let mut entity = world.entity_mut(me);
    entity.remove::<(Moving, MoveEnding)>();
    if reached(at, target, within, height) || route_end(&route).is_some_and(|end| reached(at, end, within, height)) {
        entity.insert(MoveEnding(MoveEnd::Arrived));
        return MoveResult::AtGoal;
    }
    entity.insert(Moving { goal, within, route, checked_at: at, trying_for: 0.0, paused: false, links_reached: Vec::new() });
    MoveResult::Done
}

/// How to go from `at` to `target` as the level is now: `None` if its mesh has no
/// way there.
fn route_now(world: &mut World, at: Vec3, target: Vec3) -> Option<Route> {
    build::look_for_bounds(world);
    let navigation = world.resource::<Navigation>();
    if navigation.is_unbounded() {
        return Some(Route::Straight);
    }
    let Some(mesh) = navigation.mesh() else { return Some(Route::Waiting) };
    let mut corners = mesh.find_path(at, target, Vec3::ZERO)?;
    corners.remove(0);
    Some(Route::Path { corners, found_for: target })
}

/// Where a route ends on the mesh, if it's a path.
fn route_end(route: &Route) -> Option<Vec3> {
    match route {
        Route::Path { corners, .. } => corners.last().copied(),
        _ => None,
    }
}

pub(crate) fn move_to(world: &mut World, me: Entity, place: Vec3, within: f32) -> MoveResult {
    request(world, me, Goal::Place(place), within)
}

pub(crate) fn move_to_object(world: &mut World, me: Entity, goal: Entity, within: f32) -> MoveResult {
    if goal == me {
        return MoveResult::Failed;
    }
    request(world, me, Goal::Object(goal), within)
}

/// Ends the move under way with `on_move_done(Stopped)`; nothing if there's none.
pub(crate) fn stop(world: &mut World, me: Entity) {
    let Ok(mut entity) = world.get_entity_mut(me) else { return };
    if entity.take::<Moving>().is_some() {
        entity.insert(MoveEnding(MoveEnd::Stopped));
    }
}

/// Pauses the move under way: it stands where it is, not counted as blocked, until
/// [`resume`]; false if there's none.
pub(crate) fn pause(world: &mut World, me: Entity) -> bool {
    let Some(mut moving) = world.get_mut::<Moving>(me) else { return false };
    moving.paused = true;
    true
}

/// Goes on with the move [`pause`] paused; false if there's no move under way.
pub(crate) fn resume(world: &mut World, me: Entity) -> bool {
    let at = world.get::<Transform>(me).map(|t| t.translation);
    let Some(mut moving) = world.get_mut::<Moving>(me) else { return false };
    if moving.paused {
        moving.paused = false;
        // The time it stood doesn't count toward being blocked.
        moving.checked_at = at.unwrap_or(moving.checked_at);
        moving.trying_for = 0.0;
    }
    true
}

/// Whether `me`'s move is under way, and how.
pub(crate) fn move_status(world: &World, me: Entity) -> MoveStatus {
    match world.get::<Moving>(me) {
        None => MoveStatus::Idle,
        Some(moving) if moving.paused => MoveStatus::Paused,
        Some(Moving { route: Route::Waiting, .. }) => MoveStatus::Waiting,
        Some(_) => MoveStatus::Moving,
    }
}

/// The Navigation Links ([`links`]) the way from `from` to `to` goes through, in
/// the order it comes to them: along [`find_path`]'s way, straight on a level
/// without Navigation Bounds; none if there's no way (or the mesh isn't built yet).
pub(crate) fn links_on_path(world: &mut World, from: Vec3, to: Vec3) -> Vec<Entity> {
    let mesh = mesh_now(world);
    let unbounded = world.resource::<Navigation>().is_unbounded();
    links::links_on_path(world, mesh.as_deref(), unbounded, from, to)
}

/// The shortest way from `from` to `to` across the level's navigation mesh: where
/// it starts on it, each corner, where it ends. Empty if there's no mesh (yet),
/// either is off it, or there's no way.
pub(crate) fn find_path(world: &mut World, from: Vec3, to: Vec3) -> Vec<Vec3> {
    let Some(mesh) = mesh_now(world) else { return Vec::new() };
    mesh.find_path(from, to, Vec3::ZERO).unwrap_or_default()
}

/// The nearest place on the mesh to `point`, within `extent` each way (0 or less:
/// [`DEFAULT_EXTENT`]'s).
pub(crate) fn project_point(world: &mut World, point: Vec3, extent: Vec3) -> Option<Vec3> {
    let extent = if extent.is_nan() { Vec3::ZERO } else { extent };
    mesh_now(world)?.project(point, extent).map(|(_, at)| at)
}

/// A random place on the mesh that can be walked to from `origin`, at most
/// `radius` from it across.
pub(crate) fn random_point(world: &mut World, origin: Vec3, radius: f32) -> Option<Vec3> {
    let mesh = mesh_now(world)?;
    mesh.random_point(origin, radius, &mut world.resource_mut::<NavRandom>().0)
}

/// Whether the level has Navigation Bounds whose mesh isn't built yet.
pub(crate) fn is_building(world: &mut World) -> bool {
    build::look_for_bounds(world);
    world.resource::<Navigation>().is_building()
}

/// On an object or a component set not to affect navigation (its level's
/// [`crate::level::LevelObjectData::affects_navigation`], or game code's
/// `nav.set_affects_navigation`): the level's navigation mesh is built as if it,
/// and all that's on it, weren't there, as characters are left out. For what
/// opens or moves out of the way, as a door. Unreal: a primitive component's
/// `bCanEverAffectNavigation` off.
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct AffectsNoNavigation;

/// Whether what `e` stands for is left out of the mesh: it or anything it's on
/// ([`AffectsNoNavigation`]), by `off` and `parent`.
pub(crate) fn left_out(e: Entity, off: impl Fn(Entity) -> bool, parent: impl Fn(Entity) -> Option<Entity>) -> bool {
    let mut at = Some(e);
    while let Some(e) = at {
        if off(e) {
            return true;
        }
        at = parent(e);
    }
    false
}

/// Whether `of`'s own setting has it affect navigation; false if it's gone.
pub(crate) fn affects_navigation(world: &World, of: Entity) -> bool {
    world.get_entity(of).is_ok_and(|entity| !entity.contains::<AffectsNoNavigation>())
}

/// Sets whether `of` affects navigation; false if it's gone. While playing, a
/// change has the mesh built again (moves wait for it, as when play starts).
pub(crate) fn set_affects_navigation(world: &mut World, of: Entity, on: bool) -> bool {
    let Ok(mut entity) = world.get_entity_mut(of) else { return false };
    if entity.contains::<AffectsNoNavigation>() != on {
        return true; // as it is
    }
    match on {
        true => drop(entity.remove::<AffectsNoNavigation>()),
        false => drop(entity.insert(AffectsNoNavigation)),
    }
    let playing = world.get_resource::<State<EngineMode>>().is_some_and(|mode| *mode.get() == EngineMode::Playing);
    if playing {
        let mut navigation = world.resource_mut::<Navigation>();
        // Not the level the mesh beside it was built for any more.
        navigation.at_start = None;
        if matches!(navigation.state, build::NavState::Building(_) | build::NavState::Built(_)) {
            navigation.state = build::NavState::Unknown;
        }
    }
    true
}

fn mesh_now(world: &mut World) -> Option<std::sync::Arc<NavMesh>> {
    build::look_for_bounds(world);
    world.resource::<Navigation>().mesh()
}

/// Whether a move of `me` is under way.
#[cfg(test)]
fn is_moving(world: &World, me: Entity) -> bool {
    world.get::<Moving>(me).is_some()
}

fn goal_location(world: &World, goal: Goal) -> Option<Vec3> {
    match goal {
        Goal::Place(place) => Some(place),
        Goal::Object(object) => {
            let object = world.get_entity(object).ok().filter(|e| !e.contains::<Disabled>())?;
            Some(object.get::<GlobalTransform>().map_or_else(
                || object.get::<Transform>().map(|t| t.translation),
                |t| Some(t.translation()),
            )?)
        }
    }
}

/// Close enough across, and not a floor above or below (Unreal checks the
/// acceptance radius across and the agent's height up and down).
fn reached(at: Vec3, target: Vec3, within: f32, height: f32) -> bool {
    let across = (target - at).with_y(0.0).length();
    across <= within + SLACK && (target.y - at.y).abs() <= height
}

/// Reports endings asked for in events, then moves every character with a move
/// one frame on: adds its input toward the goal, or the next corner of its path,
/// or ends it.
fn follow_moves(
    world: &mut World,
    endings: &mut QueryState<(Entity, &MoveEnding)>,
    moving: &mut QueryState<Entity, With<Moving>>,
) {
    let ended: Vec<(Entity, MoveEnd)> = endings.iter(world).map(|(e, end)| (e, end.0)).collect();
    for (e, how) in ended {
        world.entity_mut(e).remove::<MoveEnding>();
        call_actor(world, e, Call::MoveDone(how));
    }

    let ready = world.resource::<CollisionReady>().is_ready();
    let dt = world.resource::<Time>().delta_secs();
    let moving: Vec<Entity> = moving.iter(world).collect();
    for e in moving {
        let Some(mut m) = world.get::<Moving>(e).cloned() else { continue };
        if m.paused {
            // It stands until resumed; the object it goes to removed meanwhile ends it.
            if goal_location(world, m.goal).is_none() {
                world.entity_mut(e).remove::<Moving>();
                call_actor(world, e, Call::MoveDone(MoveEnd::Stopped));
            }
            continue;
        }
        let (Some(at), Some(character)) = (world.get::<Transform>(e).map(|t| t.translation), world.get::<Character>(e))
        else {
            continue;
        };
        let character = character.clone();
        let end = match goal_location(world, m.goal) {
            None => Some(MoveEnd::Stopped),
            Some(target) => match follow_route(world, &mut m, at, target, character.walk_speed * dt) {
                None => Some(MoveEnd::Blocked),
                Some(_) if reached(at, target, m.within, character.height) => Some(MoveEnd::Arrived),
                Some(_) if route_end(&m.route).is_some_and(|end| reached(at, end, m.within, character.height)) => {
                    Some(MoveEnd::Arrived)
                }
                Some(toward) if reached_link(world, e, &mut m, at, toward, &character, dt) => {
                    // Its class was told (it may have paused, stopped or replaced
                    // the move): it moves on next frame.
                    None
                }
                Some(toward) => {
                    // Only while it can really move: not while the level loads or its
                    // mesh is built, or a tool holds it.
                    let mut blocked = false;
                    let free = world.get::<CharacterMotion>(e).is_some() && world.get::<ObjectHeld>(e).is_none();
                    if ready && free && toward.is_some() {
                        m.trying_for += dt;
                        if m.trying_for >= BLOCKED_SECONDS {
                            blocked = at.distance(m.checked_at) < BLOCKED_DISTANCE;
                            m.checked_at = at;
                            m.trying_for = 0.0;
                        }
                    }
                    let last = !matches!(&m.route, Route::Path { corners, .. } if corners.len() > 1);
                    if !blocked {
                        world.entity_mut(e).insert(m.clone());
                        if let Some(toward) = toward {
                            add_input_toward(world, e, at, toward, &character, dt, last);
                        }
                    }
                    blocked.then_some(MoveEnd::Blocked)
                }
            },
        };
        if let Some(how) = end {
            world.entity_mut(e).remove::<Moving>();
            call_actor(world, e, Call::MoveDone(how));
        }
    }
}

/// Whether the way ahead of a move comes to a Navigation Link it hasn't told of
/// yet, within [`LINK_AHEAD`] and a frame's step of touching it: if so its class is
/// told (`on_move_reached_link`), the move as it is now kept first so the class can
/// pause it.
fn reached_link(world: &mut World, e: Entity, m: &mut Moving, at: Vec3, toward: Option<Vec3>, character: &Character, dt: f32) -> bool {
    let Some(toward) = toward else { return false };
    let mut way = vec![at, toward];
    if let Route::Path { corners, .. } = &m.route {
        way.extend(corners.iter().skip(1));
    }
    let boxes = links::link_boxes(world, Some(e));
    if boxes.is_empty() {
        return false;
    }
    let ahead = LINK_AHEAD + character.walk_speed * dt;
    let met = links::links_along(&boxes, &way, character.radius, character.height, ahead);
    let Some(link) = met.into_iter().map(|(link, _)| link).find(|link| !m.links_reached.contains(link)) else {
        return false;
    };
    m.links_reached.push(link);
    world.entity_mut(e).insert(m.clone());
    call_actor(world, e, Call::MoveReachedLink(link));
    true
}

/// Where a move goes this frame, its path found (again) if it has to be: the goal
/// itself, or the next corner still to pass; `Some(None)` while it waits for the
/// level's mesh; `None` if there's no way.
fn follow_route(world: &mut World, m: &mut Moving, at: Vec3, target: Vec3, step: f32) -> Option<Option<Vec3>> {
    let again = match &m.route {
        Route::Waiting => true,
        Route::Path { found_for, .. } => matches!(m.goal, Goal::Object(_)) && found_for.distance(target) > REPATH_DISTANCE,
        Route::Straight => false,
    };
    if again {
        m.route = route_now(world, at, target)?;
    }
    match &mut m.route {
        Route::Straight => Some(Some(target)),
        Route::Waiting => Some(None),
        Route::Path { corners, .. } => {
            while corners.len() > 1 && (corners[0] - at).with_y(0.0).length() <= CORNER_REACHED.max(step) {
                corners.remove(0);
            }
            // The last leg to an object goes to where it is now.
            let last = *corners.last()?;
            Some(Some(if corners.len() == 1 && matches!(m.goal, Goal::Object(_)) { target.with_y(last.y) } else { corners[0] }))
        }
    }
}

/// Full speed toward `toward`; less in the last frame of the last leg, so it
/// doesn't overshoot.
fn add_input_toward(world: &mut World, e: Entity, at: Vec3, toward: Vec3, character: &Character, dt: f32, last: bool) {
    let Some(mut pawn) = world.get_mut::<Pawn>(e) else { return };
    let way = (toward - at).with_y(0.0);
    let step = character.walk_speed * dt;
    let scale = if step > 0.0 && last { (way.length() / step).min(1.0) } else { 1.0 };
    pawn.movement += way.normalize_or_zero() * scale;
}

fn forget_moves(mut commands: Commands, moves: Query<Entity, Or<(With<Moving>, With<MoveEnding>)>>) {
    for e in &moves {
        commands.entity(e).remove::<(Moving, MoveEnding)>();
    }
}

fn forget_random(mut random: ResMut<NavRandom>) {
    random.0 = 0;
}

#[cfg(test)]
mod tests {
    use serde::{Deserialize, Serialize};

    use super::*;
    use crate::{
        actor::{Actor, ActorAppExt, ActorContext, ActorData, ClassFields},
        level::{spawn_object, LevelObject, LevelObjectData, ObjectKind, Shape},
        project::ProjectSettings,
        testing::{floor, run, solid, stop, test_app},
    };
    use super::saved::navigation_file;

    /// Goes where its fields say and writes down how each move ended.
    #[derive(Component, Default, Serialize, Deserialize, ClassFields)]
    #[serde(default)]
    #[require(Character)]
    struct Goer {
        x: f32,
        z: f32,
        within: f32,
        /// An object to go to instead of the place.
        follow: String,
        /// Stop after this many seconds; 0 never.
        stop_after: f32,
        /// Pauses its move at each Navigation Link it comes to.
        pause_at_links: bool,
        #[serde(skip)]
        asked: Option<MoveResult>,
    }

    /// The Navigation Links goers were told they came to, and by whom.
    #[derive(Resource, Default)]
    struct LinksReached(Vec<(Entity, Entity)>);

    /// A pawn that isn't a character: stands where it's placed.
    #[derive(Component, Default, Serialize, Deserialize, ClassFields)]
    #[serde(default)]
    #[require(crate::character::Pawn)]
    struct Sentry {
        awake: bool,
    }
    impl Actor for Sentry {}

    /// Neither: what it's on stays as solid as it was.
    #[derive(Component, Default, Serialize, Deserialize, ClassFields)]
    #[serde(default)]
    struct Marker {
        note: String,
    }
    impl Actor for Marker {}

    #[derive(Resource, Default)]
    struct Ended(Vec<MoveEnd>);

    impl Actor for Goer {
        fn on_begin(&mut self, ctx: &mut ActorContext) {
            ctx.movement().set_max_walk_speed(2.0);
            self.asked = Some(match ctx.world().find(&self.follow) {
                Some(object) => ctx.nav().move_to_object(object, self.within),
                None => ctx.nav().move_to(Vec3::new(self.x, 0.0, self.z), self.within),
            });
        }
        fn on_tick(&mut self, ctx: &mut ActorContext, _dt: f32) {
            if self.stop_after > 0.0 && ctx.world().time_seconds() >= self.stop_after {
                ctx.nav().stop();
            }
        }
        fn on_move_done(&mut self, ctx: &mut ActorContext, how: MoveEnd) {
            ctx.ecs.resource_mut::<Ended>().0.push(how);
        }
        fn on_move_reached_link(&mut self, ctx: &mut ActorContext, link: Entity) {
            let me = ctx.me();
            ctx.ecs.resource_mut::<LinksReached>().0.push((me, link));
            if self.pause_at_links {
                assert!(ctx.nav().pause());
                assert_eq!(ctx.nav().move_status(), MoveStatus::Paused);
            }
        }
    }

    fn app() -> App {
        let mut app = test_app(60.0);
        app.init_resource::<Ended>().init_resource::<LinksReached>().add_actor::<Goer>().add_actor::<Sentry>().add_actor::<Marker>();
        spawn_object(app.world_mut(), &floor());
        app
    }

    fn goer(app: &mut App, fields: &[(&str, &str)]) -> Entity {
        let mut actor = ActorData::new("Goer");
        for (field, value) in fields {
            actor.set(field, value).unwrap();
        }
        let data = LevelObjectData::new("Goer", Transform::IDENTITY, ObjectKind::Mannequin).with_actor(actor);
        spawn_object(app.world_mut(), &data)
    }

    fn ended(app: &App) -> Vec<MoveEnd> {
        app.world().resource::<Ended>().0.clone()
    }

    #[test]
    fn walks_to_a_place_at_its_speed_and_says_it_arrived() {
        let mut app = app();
        let g = goer(&mut app, &[("x", "3.0"), ("within", "0.5")]);
        run(&mut app, 1.0);
        assert_eq!(app.world().get::<Goer>(g).unwrap().asked, Some(MoveResult::Done));
        let x = app.world().get::<Transform>(g).unwrap().translation.x;
        assert!(x > 0.5 && x < 2.1, "at 2 m/s, once the level is ready: {x}");
        assert!(ended(&app).is_empty());
        run(&mut app, 2.0);
        let x = app.world().get::<Transform>(g).unwrap().translation.x;
        assert!((2.45..2.6).contains(&x), "stops within 0.5 m: {x}");
        assert_eq!(ended(&app), [MoveEnd::Arrived]);
        // Its input was for those frames only.
        run(&mut app, 0.5);
        let still = app.world().get::<Transform>(g).unwrap().translation.x;
        assert!((still - x).abs() < 0.01, "{x} -> {still}");

        stop(&mut app);
        assert!(!is_moving(app.world(), g));
    }

    #[test]
    fn already_there_and_impossible_moves() {
        let mut app = app();
        let g = goer(&mut app, &[("x", "0.2"), ("within", "0.5")]);
        run(&mut app, 0.1);
        assert_eq!(app.world().get::<Goer>(g).unwrap().asked, Some(MoveResult::AtGoal));
        assert_eq!(ended(&app), [MoveEnd::Arrived], "reported like Unreal's immediate finish");

        // Not a character.
        let thing = spawn_object(app.world_mut(), &LevelObjectData::new("Thing", Transform::IDENTITY, ObjectKind::Empty));
        let mut ctx = ActorContext { ecs: app.world_mut(), entity: thing };
        assert_eq!(ctx.nav().move_to(Vec3::X * 5.0, 0.1), MoveResult::Failed);
        let mut ctx = ActorContext { ecs: app.world_mut(), entity: g };
        assert_eq!(ctx.nav().move_to_object(Entity::PLACEHOLDER, 0.1), MoveResult::Failed);
        assert_eq!(ctx.nav().move_to(Vec3::NAN, 0.1), MoveResult::Failed);
        ctx.nav().stop(); // nothing under way: no event
        run(&mut app, 0.1);
        assert_eq!(ended(&app), [MoveEnd::Arrived]);
    }

    #[test]
    fn follows_an_object_until_it_is_removed() {
        let mut app = app();
        let target = spawn_object(
            app.world_mut(),
            &LevelObjectData::new("Target", Transform::from_xyz(0.0, 0.0, -6.0), ObjectKind::Empty),
        );
        let g = goer(&mut app, &[("follow", "\"Target\""), ("within", "1.0")]);
        run(&mut app, 0.5);
        app.world_mut().get_mut::<Transform>(target).unwrap().translation = Vec3::new(6.0, 0.0, -6.0);
        run(&mut app, 0.5);
        let at = app.world().get::<Transform>(g).unwrap().translation;
        let mut ctx = ActorContext { ecs: app.world_mut(), entity: g };
        ctx.world().despawn(target);
        run(&mut app, 0.1);
        assert!(at.x > 0.1, "turned toward where it went: {at}");
        assert_eq!(ended(&app), [MoveEnd::Stopped]);
    }

    #[test]
    fn a_wall_blocks_it_and_stop_stops_it() {
        let mut app = app();
        let wall = solid(Shape::Cuboid { size: [4.0, 2.0, 0.2] }, Transform::from_xyz(0.0, 1.0, -1.5));
        spawn_object(app.world_mut(), &wall);
        goer(&mut app, &[("z", "-5.0")]);
        run(&mut app, 3.0);
        assert_eq!(ended(&app), [MoveEnd::Blocked]);

        let mut app = self::app();
        let g = goer(&mut app, &[("z", "-50.0"), ("stop_after", "0.6")]);
        run(&mut app, 1.0);
        assert_eq!(ended(&app), [MoveEnd::Stopped]);
        let z = app.world().get::<Transform>(g).unwrap().translation.z;
        run(&mut app, 0.5);
        assert_eq!(app.world().get::<Transform>(g).unwrap().translation.z, z, "stopped");
    }

    /// Navigation Bounds 20 m across round the middle, from the floor up.
    fn bounds() -> LevelObjectData {
        let bounds = NavigationBounds { size: [20.0, 4.0, 20.0] };
        LevelObjectData::new("Navigation Bounds", Transform::from_xyz(0.0, 2.0, 0.0), ObjectKind::NavigationBounds(bounds))
    }

    /// A wall 6 m wide from x -4 to 2 at z -1.5, between the goer and z -5.
    fn wall() -> LevelObjectData {
        solid(Shape::Cuboid { size: [6.0, 2.0, 0.2] }, Transform::from_xyz(-1.0, 1.0, -1.5))
    }

    fn at(app: &App, e: Entity) -> Vec3 {
        app.world().get::<Transform>(e).unwrap().translation
    }

    /// Frames go on until the level's mesh is built (at most 1000, a little apart).
    fn until_built(app: &mut App) {
        for _ in 0..1000 {
            if app.world().resource::<Navigation>().mesh().is_some() {
                return;
            }
            app.update();
            // The build runs on another thread, in its own time: also while other tests run.
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        panic!("the mesh wasn't built");
    }

    #[test]
    fn with_bounds_it_walks_round_a_wall() {
        let mut app = app();
        spawn_object(app.world_mut(), &bounds());
        spawn_object(app.world_mut(), &wall());
        let g = goer(&mut app, &[("z", "-5.0"), ("within", "0.3")]);
        // Asked before the mesh was built: on its way, waiting for it.
        app.update();
        assert_eq!(app.world().get::<Goer>(g).unwrap().asked, Some(MoveResult::Done));
        let (mut widest, mut narrowest): (f32, f32) = (0.0, 0.0);
        for _ in 0..(8.0 * 60.0) as u32 {
            app.update();
            widest = widest.max(at(&app, g).x);
            narrowest = narrowest.min(at(&app, g).x);
            if !ended(&app).is_empty() {
                break;
            }
        }
        assert_eq!(ended(&app), [MoveEnd::Arrived]);
        let there = at(&app, g);
        assert!(there.xz().distance(Vec2::new(0.0, -5.0)) < 0.35, "{there}");
        assert!(widest > 2.0, "went round the wall's nearer end, at x 2: {widest}, {narrowest}");
    }

    #[test]
    fn with_bounds_a_way_closed_off_fails() {
        let mut app = app();
        spawn_object(app.world_mut(), &bounds());
        // A box of walls round x 5, z 5.
        for (x, z, w, d) in [(5.0, 3.5, 3.2, 0.2), (5.0, 6.5, 3.2, 0.2), (3.5, 5.0, 0.2, 3.2), (6.5, 5.0, 0.2, 3.2)] {
            spawn_object(app.world_mut(), &solid(Shape::Cuboid { size: [w, 2.0, d] }, Transform::from_xyz(x, 1.0, z)));
        }
        let g = goer(&mut app, &[("x", "5.0"), ("z", "5.0")]);
        // Asked before the mesh: no way once it's built.
        until_built(&mut app);
        run(&mut app, 0.1);
        assert_eq!(ended(&app), [MoveEnd::Blocked]);
        let mut ctx = ActorContext { ecs: app.world_mut(), entity: g };
        assert_eq!(ctx.nav().move_to(Vec3::new(5.0, 0.0, 5.0), 0.1), MoveResult::Failed, "no way in");
        assert_eq!(ctx.nav().move_to(Vec3::new(30.0, 0.0, 0.0), 0.1), MoveResult::Failed, "off the mesh");
        assert_eq!(ctx.nav().move_to(Vec3::new(-3.0, 0.0, 0.0), 0.1), MoveResult::Done);
    }

    #[test]
    fn game_code_asks_the_mesh_for_ways_and_places() {
        let mut app = app();
        let thing = spawn_object(app.world_mut(), &LevelObjectData::new("Thing", Transform::IDENTITY, ObjectKind::Empty));
        let mut ctx = ActorContext { ecs: app.world_mut(), entity: thing };
        assert!(!ctx.nav().is_building(), "no bounds: nothing to build");
        assert!(ctx.nav().find_path(Vec3::ZERO, Vec3::X).is_empty() && ctx.nav().project_point(Vec3::ZERO, Vec3::ZERO).is_none());

        let mut app = self::app();
        spawn_object(app.world_mut(), &bounds());
        spawn_object(app.world_mut(), &wall());
        let thing = spawn_object(app.world_mut(), &LevelObjectData::new("Thing", Transform::IDENTITY, ObjectKind::Empty));
        let mut ctx = ActorContext { ecs: app.world_mut(), entity: thing };
        assert!(ctx.nav().is_building(), "bounds, not built yet");
        assert!(ctx.nav().find_path(Vec3::ZERO, Vec3::new(0.0, 0.0, -5.0)).is_empty(), "not yet");
        until_built(&mut app);
        let mut ctx = ActorContext { ecs: app.world_mut(), entity: thing };
        assert!(!ctx.nav().is_building());
        // Any object can ask (Unreal's navigation system is the world's).
        let path = ctx.nav().find_path(Vec3::ZERO, Vec3::new(0.0, 0.0, -5.0));
        assert!(path.len() >= 3 && path.iter().any(|p| p.x > 2.0), "round the wall: {path:?}");
        assert!(path[0].xz().length() < 0.01 && path.last().unwrap().xz().distance(Vec2::new(0.0, -5.0)) < 0.01);
        let on = ctx.nav().project_point(Vec3::new(1.0, 1.0, 1.0), Vec3::ZERO).unwrap();
        assert!(on.xz().distance(Vec2::ONE) < 0.01 && on.y.abs() < 0.2, "{on}");
        assert!(ctx.nav().project_point(Vec3::new(-1.0, 0.0, -1.5), Vec3::splat(0.1)).is_none(), "in the wall");
        assert!(ctx.nav().project_point(Vec3::new(-1.0, 0.0, -1.5), Vec3::new(1.0, 1.0, 1.0)).is_some(), "beside it, looking further");
        for _ in 0..20 {
            let random = ctx.nav().random_point(Vec3::ZERO, 3.0).unwrap();
            assert!(random.xz().length() <= 3.0 + 1e-3, "{random}");
        }
        assert!(ctx.nav().random_point(Vec3::new(50.0, 0.0, 0.0), 3.0).is_none(), "off the mesh");
        // Forgotten as play stops.
        stop(&mut app);
        assert!(app.world().resource::<Navigation>().mesh().is_none());
    }

    #[test]
    fn with_bounds_it_follows_an_object_round_a_wall() {
        let mut app = app();
        spawn_object(app.world_mut(), &bounds());
        spawn_object(app.world_mut(), &wall());
        let target = spawn_object(app.world_mut(), &LevelObjectData::new("Target", Transform::from_xyz(0.0, 0.0, -4.0), ObjectKind::Empty));
        let g = goer(&mut app, &[("follow", "\"Target\""), ("within", "0.5")]);
        until_built(&mut app);
        run(&mut app, 1.0);
        // It moves on, along the wall's far side: the way is found again.
        app.world_mut().get_mut::<Transform>(target).unwrap().translation = Vec3::new(-3.0, 0.0, -3.0);
        for _ in 0..(10.0 * 60.0) as u32 {
            app.update();
            if !ended(&app).is_empty() {
                break;
            }
        }
        assert_eq!(ended(&app), [MoveEnd::Arrived]);
        assert!(at(&app, g).xz().distance(Vec2::new(-3.0, -3.0)) < 0.6, "{}", at(&app, g));
    }

    /// Whether the mesh has room to stand at `x, z` (on the floor, within 10 cm).
    fn walkable(mesh: &NavMesh, x: f32, z: f32) -> bool {
        mesh.project(Vec3::new(x, 0.0, z), Vec3::new(0.1, 1.0, 0.1)).is_some()
    }

    /// Frames go on until the mesh shown is a new one (at most 1000, a little apart), never none meanwhile.
    fn until_shown_anew(app: &mut App, before: Option<&std::sync::Arc<NavMesh>>) -> std::sync::Arc<NavMesh> {
        for _ in 0..1000 {
            app.update();
            std::thread::sleep(std::time::Duration::from_millis(2));
            let shown = app.world().resource::<Navigation>().shown();
            match (shown, before) {
                (Some(now), Some(before)) if std::sync::Arc::ptr_eq(&now, before) => {}
                (Some(now), _) => return now,
                (None, Some(_)) => panic!("the mesh before wasn't shown while the next was built"),
                (None, None) => {}
            }
        }
        panic!("no new mesh");
    }

    /// The test app while editing, the level's mesh kept up to date as the editor asks.
    fn editing_app() -> App {
        let mut app = app();
        stop(&mut app);
        app.init_resource::<UpdateNavigationWhileEditing>().init_resource::<ProjectSettings>();
        app
    }

    #[test]
    fn while_editing_the_mesh_is_built_again_a_moment_after_the_level_changes() {
        let mut app = editing_app();
        spawn_object(app.world_mut(), &bounds());
        let wall = spawn_object(app.world_mut(), &wall());
        let mesh = until_shown_anew(&mut app, None);
        assert!(!walkable(&mesh, -1.0, -1.5), "the wall is in it");
        assert!(walkable(&mesh, -1.0, 1.0));

        // Moved: built again once it's left alone, the old one shown meanwhile.
        app.world_mut().get_mut::<Transform>(wall).unwrap().translation.x = 7.0;
        app.update();
        assert!(app.world().resource::<Navigation>().edited_at.is_some(), "noticed");
        for _ in 0..5 {
            app.update();
            assert!(std::sync::Arc::ptr_eq(&app.world().resource::<Navigation>().shown().unwrap(), &mesh), "not yet: it may still be dragged");
        }
        let moved = until_shown_anew(&mut app, Some(&mesh));
        assert!(walkable(&moved, -1.0, -1.5) && !walkable(&moved, 7.0, -1.5), "the wall where it is now");

        // A wider walker (Project Settings > Navigation): kept further from the wall.
        assert!(walkable(&moved, 7.0, -0.8), "0.6 m from the wall, a 0.4 m walker");
        app.world_mut().resource_mut::<ProjectSettings>().navigation.walker_radius = 1.0;
        let wider = until_shown_anew(&mut app, Some(&moved));
        assert!(!walkable(&wider, 7.0, -0.8) && walkable(&wider, 7.0, -0.2), "a 1 m walker");

        // Another level opened: the mesh before isn't shown for it, its own is built.
        app.init_resource::<crate::level::CurrentLevel>().init_resource::<crate::bake::BakeCountdown>();
        app.world_mut().resource_mut::<crate::level::CurrentLevel>().generation = 7;
        app.update();
        assert!(app.world().resource::<Navigation>().shown().is_none(), "not the level before's");
        let again = until_shown_anew(&mut app, None);
        assert!(walkable(&again, -1.0, -1.5));

        // The bounds removed: none.
        let bounds = app.world_mut().query::<(Entity, &crate::level::LevelObject)>().iter(app.world()).find(|(_, o)| matches!(o.0, ObjectKind::NavigationBounds(_))).unwrap().0;
        app.world_mut().despawn(bounds);
        run(&mut app, 0.5);
        assert!(app.world().resource::<Navigation>().shown().is_none());
        assert!(app.world().resource::<Navigation>().is_unbounded());
    }

    #[test]
    fn nothing_is_built_while_editing_unless_the_editor_asks() {
        let mut app = app();
        stop(&mut app);
        spawn_object(app.world_mut(), &bounds());
        run(&mut app, 1.0);
        assert!(app.world().resource::<Navigation>().shown().is_none());
        assert!(!app.world().resource::<Navigation>().is_building() && !app.world().resource::<Navigation>().is_unbounded(), "not even looked at");
    }

    /// Marks every mesh changed each frame, as Bevy does for a mesh whose material
    /// changed (lit per vertex, a light that flickers changes every material each
    /// frame), and where it is, as what shows a mesh's baked light anew does.
    fn drawing_changes_each_frame(mut meshes: Query<(&mut Mesh3d, &mut GlobalTransform)>) {
        for (mut mesh, mut at) in &mut meshes {
            mesh.set_changed();
            at.set_changed();
        }
    }

    /// The editor's mesh is built while what's drawn changes each frame and, lit per
    /// vertex, light is baked in the background and lands on the wall; built again
    /// when the wall's mesh is another shape.
    fn built_while_only_drawing_changes(method: crate::render::lighting::LightingMethod) {
        use crate::{
            bake::{BakeLightingRequest, BakePlugin, BakeSettings, LightBaked},
            render::lighting::{ActiveLightingMethod, LightingMethod},
        };
        let mut app = crate::testing::test_app_with(60.0, BakePlugin);
        spawn_object(app.world_mut(), &floor());
        stop(&mut app);
        app.init_resource::<UpdateNavigationWhileEditing>()
            .init_resource::<ProjectSettings>()
            .insert_resource(BakeSettings { in_background: true, bake_on_startup: false, ..default() })
            .insert_resource(ActiveLightingMethod(method))
            .add_systems(PostUpdate, drawing_changes_each_frame);
        spawn_object(app.world_mut(), &bounds());
        let wall = spawn_object(app.world_mut(), &wall().with_static());
        app.world_mut().send_event(BakeLightingRequest);
        let per_vertex = method == LightingMethod::PerVertex;
        let mesh = until_shown_anew(&mut app, None);
        assert!(!walkable(&mesh, -1.0, -1.5), "the wall is in it");
        crate::testing::until_baked(&mut app);
        assert_eq!(app.world().get::<LightBaked>(wall).is_some(), per_vertex, "baked lit per vertex only");
        let shown_before = app.world().get::<Mesh3d>(wall).unwrap().0.clone();
        if !per_vertex {
            // Showing a lightmap's copy of its mesh instead.
            let copy = app.world().resource::<Assets<Mesh>>().get(&shown_before).unwrap().clone();
            let copy = app.world_mut().resource_mut::<Assets<Mesh>>().add(copy);
            let lightmapped = crate::lightmap::Lightmapped::for_test(shown_before.clone(), copy.id());
            app.world_mut().entity_mut(wall).insert((Mesh3d(copy), lightmapped));
        }
        for _ in 0..30 {
            app.update();
            let navigation = app.world().resource::<Navigation>();
            assert!(navigation.edited_at.is_none() && !navigation.is_building(), "nothing that changes the mesh");
            assert!(std::sync::Arc::ptr_eq(&navigation.shown().unwrap(), &mesh));
        }

        // Its mesh another shape (as a shape's size edited makes it): 2 m wide, from x -2 to 0.
        let shorter = app.world_mut().resource_mut::<Assets<Mesh>>().add(Cuboid::new(2.0, 2.0, 0.2));
        let mut entity = app.world_mut().entity_mut(wall);
        entity.remove::<(crate::render::texture_layers::OwnMesh, crate::lightmap::Lightmapped)>().insert(Mesh3d(shorter));
        app.update();
        assert!(app.world().resource::<Navigation>().edited_at.is_some(), "noticed");
        let shorter = until_shown_anew(&mut app, Some(&mesh));
        assert!(walkable(&shorter, -3.5, -1.5) && !walkable(&shorter, -1.0, -1.5), "the wall as it is now");
    }

    #[test]
    fn while_editing_the_mesh_is_built_though_whats_drawn_changes_each_frame_lit_per_vertex() {
        built_while_only_drawing_changes(crate::render::lighting::LightingMethod::PerVertex);
    }

    #[test]
    fn while_editing_the_mesh_is_built_though_whats_drawn_changes_each_frame_lit_per_pixel() {
        built_while_only_drawing_changes(crate::render::lighting::LightingMethod::PerPixel);
    }

    #[test]
    fn play_builds_its_own_mesh() {
        let mut app = editing_app();
        spawn_object(app.world_mut(), &bounds());
        let wall = spawn_object(app.world_mut(), &wall());
        let mesh = until_shown_anew(&mut app, None);
        app.world_mut().resource_mut::<NextState<EngineMode>>().set(EngineMode::Playing);
        app.update();
        assert!(app.world().resource::<Navigation>().is_building(), "not the one from editing");
        until_built(&mut app);
        let built = app.world().resource::<Navigation>().mesh().unwrap();
        assert!(!std::sync::Arc::ptr_eq(&built, &mesh) && !walkable(&built, -1.0, -1.5));

        // Changed just before Play: its own has the change.
        stop(&mut app);
        until_shown_anew(&mut app, None);
        app.world_mut().get_mut::<Transform>(wall).unwrap().translation.x = 7.0;
        app.update();
        app.world_mut().resource_mut::<NextState<EngineMode>>().set(EngineMode::Playing);
        app.update();
        until_built(&mut app);
        let built = app.world().resource::<Navigation>().mesh().unwrap();
        assert!(walkable(&built, -1.0, -1.5) && !walkable(&built, 7.0, -1.5));
    }

    #[test]
    fn bounds_placed_or_removed_while_playing_are_noticed() {
        let mut app = app();
        run(&mut app, 0.5);
        assert!(app.world().resource::<Navigation>().is_unbounded());
        let bounds = spawn_object(app.world_mut(), &bounds());
        app.update();
        assert!(app.world().resource::<Navigation>().is_building());
        until_built(&mut app);
        assert!(walkable(&app.world().resource::<Navigation>().mesh().unwrap(), 0.0, 0.0));
        app.world_mut().despawn(bounds);
        run(&mut app, 0.1);
        assert!(app.world().resource::<Navigation>().is_unbounded() && app.world().resource::<Navigation>().mesh().is_none());
    }

    #[test]
    fn another_level_opened_while_playing_waits_for_its_collision_and_has_its_own_mesh() {
        let mut app = app();
        app.init_resource::<crate::level::CurrentLevel>().init_resource::<crate::bake::BakeCountdown>();
        spawn_object(app.world_mut(), &bounds());
        until_built(&mut app);
        assert!(walkable(&app.world().resource::<Navigation>().mesh().unwrap(), -1.0, -1.5));
        assert!(app.world().resource::<CollisionReady>().is_ready());
        let mut level = crate::level::Level::empty("Next");
        level.objects = vec![floor(), bounds(), wall()];
        crate::level::replace_level(app.world_mut(), &level);
        assert!(!app.world().resource::<CollisionReady>().is_ready(), "waits for the new level's collision");
        app.update();
        assert!(app.world().resource::<Navigation>().is_building());
        until_built(&mut app);
        assert!(!walkable(&app.world().resource::<Navigation>().mesh().unwrap(), -1.0, -1.5), "the new level's wall is in it");
    }

    /// A mannequin at `x`, `z`, of `class` if one.
    fn mannequin(app: &mut App, name: &str, x: f32, z: f32, class: Option<&str>) -> Entity {
        let mut data = LevelObjectData::new(name, Transform::from_xyz(x, 0.0, z), ObjectKind::Mannequin);
        data.actor = class.map(ActorData::new);
        spawn_object(app.world_mut(), &data)
    }

    /// Frames go on until the goer has asked its way (as play starts).
    fn until_asked(app: &mut App, g: Entity) -> Option<MoveResult> {
        for _ in 0..300 {
            if let Some(asked) = app.world().get::<Goer>(g).and_then(|goer| goer.asked) {
                return Some(asked);
            }
            app.update();
        }
        None
    }

    #[test]
    fn a_pawn_or_character_placed_while_editing_is_no_hole_in_the_mesh() {
        let mut app = editing_app();
        let classes = &app.world().resource::<crate::actor::ActorRegistry>().0;
        assert!(classes["Goer"].pawn, "#[require(Character)], which requires Pawn");
        assert!(classes["Sentry"].pawn, "#[require(Pawn)]");
        assert!(!classes["Marker"].pawn);
        spawn_object(app.world_mut(), &bounds());
        // Their classes make them a character and a pawn only as play starts.
        let g = goer(&mut app, &[("x", "3.0"), ("within", "0.3")]);
        let sentry = mannequin(&mut app, "Sentry", 3.0, -3.0, Some("Sentry"));
        assert!(app.world().get::<Character>(g).is_none() && app.world().get::<crate::character::Pawn>(sentry).is_none());
        // A mannequin without a class, or of a class that's no pawn, stays a solid
        // thing, in play too.
        mannequin(&mut app, "Dummy", -3.0, 3.0, None);
        mannequin(&mut app, "Marked", 3.0, 3.0, Some("Marker"));
        let mesh = until_shown_anew(&mut app, None);
        assert!(walkable(&mesh, 0.0, 0.0) && walkable(&mesh, 3.0, -3.0), "where the character and the pawn stand");
        assert!(!walkable(&mesh, -3.0, 3.0) && !walkable(&mesh, 3.0, 3.0), "the others are in it");

        // Play builds its own, the same, and the character finds its way from where
        // it stands.
        app.world_mut().resource_mut::<NextState<EngineMode>>().set(EngineMode::Playing);
        assert_eq!(until_asked(&mut app, g), Some(MoveResult::Done));
        until_built(&mut app);
        let in_play = app.world().resource::<Navigation>().mesh().unwrap();
        assert!(walkable(&in_play, 3.0, -3.0) && !walkable(&in_play, -3.0, 3.0) && !walkable(&in_play, 3.0, 3.0), "as while editing");
        let feet = at(&app, g);
        let mut ctx = ActorContext { ecs: app.world_mut(), entity: g };
        assert!(ctx.nav().project_point(feet, Vec3::ZERO).is_some(), "its feet are on the mesh: {feet}");
    }

    #[test]
    fn a_class_given_or_taken_away_while_editing_is_noticed() {
        let mut app = editing_app();
        spawn_object(app.world_mut(), &bounds());
        let g = mannequin(&mut app, "Goer", 0.0, 0.0, None);
        let mesh = until_shown_anew(&mut app, None);
        assert!(!walkable(&mesh, 0.0, 0.0), "a mannequin without a class is solid");
        let noticed = |app: &mut App| {
            app.update();
            app.world_mut().resource_mut::<Navigation>().edited_at.take().is_some()
        };

        // Given a character's class (as Properties > Class gives it): no longer in the mesh.
        let mut actor = ActorData::new("Goer");
        actor.set("x", "3.0").unwrap();
        actor.set("within", "0.3").unwrap();
        app.world_mut().entity_mut(g).insert(actor.clone());
        assert!(noticed(&mut app));
        app.world_mut().resource_mut::<Navigation>().edited_at = Some(0.0);
        let mesh = until_shown_anew(&mut app, Some(&mesh));
        assert!(walkable(&mesh, 0.0, 0.0));
        // Taken away: solid again.
        app.world_mut().entity_mut(g).remove::<ActorData>();
        assert!(noticed(&mut app));
        app.world_mut().resource_mut::<Navigation>().edited_at = Some(0.0);
        let mesh = until_shown_anew(&mut app, Some(&mesh));
        assert!(!walkable(&mesh, 0.0, 0.0));
        // The classes changing (game code built again: a class built on Pawn now,
        // or no longer), or an object's settings: noticed too.
        app.world_mut().resource_mut::<crate::actor::ActorRegistry>().set_changed();
        assert!(noticed(&mut app));
        app.world_mut().get_mut::<LevelObject>(g).unwrap().set_changed();
        assert!(noticed(&mut app));
        assert!(!noticed(&mut app), "nothing else changes them each frame");

        // Given again and played at once: play's mesh has no mannequin in it.
        app.world_mut().entity_mut(g).insert(actor);
        app.update();
        app.world_mut().resource_mut::<NextState<EngineMode>>().set(EngineMode::Playing);
        assert_eq!(until_asked(&mut app, g), Some(MoveResult::Done));
        until_built(&mut app);
        assert!(walkable(&app.world().resource::<Navigation>().mesh().unwrap(), 0.0, 0.0));
        // And it walks to where it was sent, round nothing.
        for _ in 0..300 {
            if !ended(&app).is_empty() {
                break;
            }
            app.update();
        }
        assert_eq!(ended(&app), vec![MoveEnd::Arrived]);
    }

    #[test]
    fn what_doesnt_affect_navigation_is_left_out_while_editing_and_in_play() {
        let mut app = editing_app();
        spawn_object(app.world_mut(), &bounds());
        let door = LevelObjectData { affects_navigation: false, ..wall() };
        let text = ron::to_string(&door).unwrap();
        assert!(text.contains("affects_navigation:false") && !ron::to_string(&wall()).unwrap().contains("affects_navigation"), "{text}");
        let read: LevelObjectData = ron::from_str(&text).unwrap();
        let wall = spawn_object(app.world_mut(), &read);
        assert!(app.world().get::<AffectsNoNavigation>(wall).is_some());
        assert!(!crate::level::object_data(app.world().entity(wall)).unwrap().affects_navigation, "kept as it's saved");
        let mesh = until_shown_anew(&mut app, None);
        assert!(walkable(&mesh, -1.0, -1.5), "as if it weren't there");

        // Set to affect it (as Properties > Collision sets it): noticed, built again round it.
        app.world_mut().entity_mut(wall).remove::<AffectsNoNavigation>();
        app.update();
        assert!(app.world().resource::<Navigation>().edited_at.is_some(), "noticed");
        let mesh = until_shown_anew(&mut app, Some(&mesh));
        assert!(!walkable(&mesh, -1.0, -1.5));
        app.world_mut().entity_mut(wall).insert(AffectsNoNavigation);
        let mesh = until_shown_anew(&mut app, Some(&mesh));
        assert!(walkable(&mesh, -1.0, -1.5));

        // Play's own leaves it out too; game code setting it builds the mesh again.
        app.world_mut().resource_mut::<NextState<EngineMode>>().set(EngineMode::Playing);
        app.update();
        until_built(&mut app);
        assert!(walkable(&app.world().resource::<Navigation>().mesh().unwrap(), -1.0, -1.5));
        let mut ctx = ActorContext { ecs: app.world_mut(), entity: wall };
        assert!(!ctx.nav().affects_navigation(wall));
        assert!(ctx.nav().set_affects_navigation(wall, true) && ctx.nav().affects_navigation(wall));
        assert!(ctx.nav().is_building(), "built again");
        until_built(&mut app);
        assert!(!walkable(&app.world().resource::<Navigation>().mesh().unwrap(), -1.0, -1.5));
        let mut ctx = ActorContext { ecs: app.world_mut(), entity: wall };
        assert!(ctx.nav().set_affects_navigation(wall, true) && !ctx.nav().is_building(), "as it was: not built again");
        app.world_mut().despawn(wall);
        let mut ctx = ActorContext { ecs: app.world_mut(), entity: Entity::PLACEHOLDER };
        assert!(!ctx.nav().set_affects_navigation(wall, false) && !ctx.nav().affects_navigation(wall), "gone");
    }

    /// A game's app that opens and saves level files, with a floor.
    fn level_app() -> App {
        let mut app = crate::testing::test_app_with(60.0, crate::level::LevelPlugin);
        app.init_resource::<Ended>().init_resource::<LinksReached>().add_actor::<Goer>().init_resource::<crate::bake::BakeCountdown>();
        spawn_object(app.world_mut(), &floor());
        app
    }

    /// An empty folder of its own for a test's level.
    fn folder(name: &str) -> std::path::PathBuf {
        let folder = std::env::temp_dir().join(format!("nos_nav_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    /// The mesh kept beside `level`, read from its file.
    fn kept(level: &std::path::Path) -> Option<saved::SavedMesh> {
        std::fs::read(navigation_file(level)).ok().map(|bytes| saved::from_bytes(&bytes).unwrap())
    }

    /// A game opens `level`: gives whether play started with the mesh kept beside it
    /// (else it's building its own), and the mesh once there is one.
    fn game_opens(level: &std::path::Path, project: ProjectSettings) -> (bool, std::sync::Arc<NavMesh>) {
        let mut app = crate::testing::test_app_with(60.0, crate::level::LevelPlugin);
        app.insert_resource(project).init_resource::<crate::bake::BakeCountdown>();
        assert!(!app.world().contains_resource::<UpdateNavigationWhileEditing>(), "a game never writes it");
        app.world_mut().send_event(crate::level::LevelCommand::Load(level.to_path_buf()));
        app.update();
        let read = app.world().resource::<Navigation>().mesh().is_some();
        until_built(&mut app);
        (read, app.world().resource::<Navigation>().mesh().unwrap())
    }

    #[test]
    fn the_mesh_is_kept_beside_the_level_and_play_and_a_game_start_with_it() {
        let folder = folder("kept");
        let level = folder.join("Hall.level.ron");
        let mut app = level_app();
        stop(&mut app);
        app.init_resource::<UpdateNavigationWhileEditing>().init_resource::<ProjectSettings>();
        spawn_object(app.world_mut(), &bounds());
        spawn_object(app.world_mut(), &wall());
        until_shown_anew(&mut app, None);
        assert!(!navigation_file(&level).exists(), "not before the level has a file");
        // Saved: the mesh goes beside it.
        app.world_mut().send_event(crate::level::LevelCommand::Save(level.clone()));
        app.update();
        app.update();
        let written = kept(&level).expect("written beside the level");
        assert_eq!(*written.mesh, *app.world().resource::<Navigation>().shown().unwrap());
        assert!(!walkable(&written.mesh, -1.0, -1.5) && walkable(&written.mesh, -1.0, 1.0));

        // Opened again and played: play starts with it, nothing built.
        app.world_mut().send_event(crate::level::LevelCommand::Load(level.clone()));
        // (The editor's mesh built again first: Play before then builds its own.)
        until_shown_anew(&mut app, None);
        app.world_mut().resource_mut::<NextState<EngineMode>>().set(EngineMode::Playing);
        app.update();
        let navigation = app.world().resource::<Navigation>();
        let mesh = navigation.mesh().expect("ready from the start");
        assert!(!navigation.is_building() && *mesh == *written.mesh);

        // A game opening it starts with it too.
        let (read, mesh) = game_opens(&level, ProjectSettings::default());
        assert!(read && *mesh == *written.mesh);
        // Unless Rebuild At Play is on: then it builds its own.
        let mut project = ProjectSettings::default();
        project.navigation.rebuild_at_play = true;
        let (read, mesh) = game_opens(&level, project);
        assert!(!read && !walkable(&mesh, -1.0, -1.5));
        // Or the walker isn't the one it was built for.
        let mut project = ProjectSettings::default();
        project.navigation.walker_radius = 0.6;
        assert!(!game_opens(&level, project).0);
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_mesh_kept_beside_a_level_that_changed_since_is_built_again() {
        let folder = folder("stale");
        let level = folder.join("Hall.level.ron");
        let mut app = level_app();
        stop(&mut app);
        app.init_resource::<UpdateNavigationWhileEditing>().init_resource::<ProjectSettings>();
        spawn_object(app.world_mut(), &bounds());
        app.world_mut().send_event(crate::level::LevelCommand::Save(level.clone()));
        until_shown_anew(&mut app, None);
        app.update();
        let written = kept(&level).expect("written");
        assert!(walkable(&written.mesh, -1.0, -1.5));

        // The level file changed (by hand, or saved by another tool) but not the mesh
        // beside it: a game builds its own, with the wall.
        let mut changed = crate::level::Level::load(&level).unwrap();
        changed.objects.push(wall());
        changed.save(&level).unwrap();
        let (read, mesh) = game_opens(&level, ProjectSettings::default());
        assert!(!read && !walkable(&mesh, -1.0, -1.5));
        assert_eq!(kept(&level), Some(written.clone()), "a game never writes it");

        // Opened in the editor: built again for the level as it's saved, and written.
        app.world_mut().send_event(crate::level::LevelCommand::Load(level.clone()));
        let mesh = until_shown_anew(&mut app, None);
        app.update();
        assert!(!walkable(&mesh, -1.0, -1.5), "the editor built it again");
        let rewritten = kept(&level).unwrap();
        assert!(!walkable(&rewritten.mesh, -1.0, -1.5), "and wrote it");

        // Moved and not saved: built again, never written; play builds its own, with the move.
        let mut objects = app.world_mut().query_filtered::<(Entity, &Transform), With<LevelObject>>();
        let wall = objects.iter(app.world()).find(|(_, at)| at.translation.z < -1.0).map(|(e, _)| e).expect("the wall");
        app.world_mut().get_mut::<Transform>(wall).unwrap().translation.x = 7.0;
        let moved = until_shown_anew(&mut app, Some(&mesh));
        app.update();
        assert!(walkable(&moved, -1.0, -1.5), "built again");
        assert_eq!(kept(&level), Some(rewritten.clone()), "not written: it isn't saved");
        app.world_mut().resource_mut::<NextState<EngineMode>>().set(EngineMode::Playing);
        app.update();
        assert!(app.world().resource::<Navigation>().is_building());
        until_built(&mut app);
        assert!(walkable(&app.world().resource::<Navigation>().mesh().unwrap(), -1.0, -1.5));

        // Saved: written with it.
        stop(&mut app);
        until_shown_anew(&mut app, None);
        app.world_mut().send_event(crate::level::LevelCommand::Save(level.clone()));
        app.update();
        assert!(walkable(&kept(&level).unwrap().mesh, -1.0, -1.5), "the move is in it");
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_change_that_leaves_the_level_as_saved_writes_the_mesh_again_and_play_right_after_builds_its_own() {
        let folder = folder("unedited");
        let level = folder.join("Hall.level.ron");
        let mut app = level_app();
        app.add_actor::<Marker>().init_resource::<crate::import::ModelImports>();
        stop(&mut app);
        app.init_resource::<UpdateNavigationWhileEditing>().init_resource::<ProjectSettings>();
        spawn_object(app.world_mut(), &bounds());
        mannequin(&mut app, "Marked", 0.0, 0.0, Some("Marker"));
        app.world_mut().send_event(crate::level::LevelCommand::Save(level.clone()));
        until_shown_anew(&mut app, None);
        app.update();
        assert!(!walkable(&kept(&level).expect("written on save").mesh, 0.0, 0.0), "a Marker is solid");

        // Its class built again on Pawn (game code built again), the level untouched:
        // the mesh beside it is written again, without it.
        app.world_mut().resource_mut::<crate::actor::ActorRegistry>().0.get_mut("Marker").unwrap().pawn = true;
        app.update();
        // Play pressed at once, before the editor built it again: play builds its own,
        // not the one beside the level (of the class as it was).
        app.world_mut().resource_mut::<NextState<EngineMode>>().set(EngineMode::Playing);
        app.update();
        assert!(app.world().resource::<Navigation>().is_building(), "its own");
        // (Only the class's flag was changed here, not what it makes: in play it's still solid.)
        until_built(&mut app);
        stop(&mut app);
        until_shown_anew(&mut app, None);
        app.update();
        assert!(walkable(&kept(&level).unwrap().mesh, 0.0, 0.0), "written again");
        // Now play starts with it.
        app.world_mut().resource_mut::<NextState<EngineMode>>().set(EngineMode::Playing);
        app.update();
        assert!(app.world().resource::<Navigation>().mesh().is_some(), "the one beside the level");

        // A model's import settings changed (read again): the same.
        stop(&mut app);
        until_shown_anew(&mut app, None);
        let files = app.world().resource::<crate::import::ModelImports>().clone();
        files.remember(&bevy::asset::AssetPath::from("Models/sofa.glb"), &crate::import::ModelImport { scale: 2.0, ..default() });
        app.update();
        app.world_mut().resource_mut::<NextState<EngineMode>>().set(EngineMode::Playing);
        app.update();
        assert!(app.world().resource::<Navigation>().is_building(), "its own");
        let _ = std::fs::remove_dir_all(&folder);
    }


    /// The levels' navigation built again before an export (`build_levels`), each
    /// level in a game's app of its own as the program runs it: of `levels` in
    /// `folder`, into `into`; what became of each and how the program ends.
    fn build_levels(folder: &std::path::Path, levels: &[&str], into: &std::path::Path, project: ProjectSettings) -> (Vec<(String, build_levels::LevelNavigation)>, Vec<AppExit>) {
        let mut app = level_app();
        app.insert_resource(project);
        stop(&mut app);
        let levels = levels.iter().map(|level| level.to_string()).collect();
        app.insert_resource(build_levels::LevelsNavigationBuild::new(folder.to_path_buf(), levels, into.to_path_buf()));
        for _ in 0..500 {
            app.update();
            if app.world().resource::<build_levels::LevelsNavigationBuild>().is_finished() {
                break;
            }
        }
        let build = app.world().resource::<build_levels::LevelsNavigationBuild>();
        assert!(build.is_finished(), "every level looked at: {:?}", build.results());
        let results = build.results().to_vec();
        (results, app.world_mut().resource_mut::<Events<AppExit>>().drain().collect())
    }

    #[test]
    fn before_an_export_a_levels_mesh_is_built_again_only_where_it_isnt_up_to_date_and_never_beside_it() {
        use build_levels::LevelNavigation;
        let folder = folder("build_levels");
        let (hall, lone, bare) = (folder.join("Hall.level.ron"), folder.join("Lone.level.ron"), folder.join("Bare.level.ron"));
        // Hall saved in the editor: its mesh kept beside it, with what it was built from.
        let mut app = level_app();
        stop(&mut app);
        app.init_resource::<UpdateNavigationWhileEditing>().init_resource::<ProjectSettings>();
        spawn_object(app.world_mut(), &bounds());
        spawn_object(app.world_mut(), &wall());
        app.world_mut().send_event(crate::level::LevelCommand::Save(hall.clone()));
        until_shown_anew(&mut app, None);
        app.update();
        let kept_hall = kept(&hall).expect("written beside it on save");
        assert!(kept_hall.inputs.is_some(), "with what it was built from");
        // Lone: the same objects, written without a mesh (by another tool); Bare: no bounds.
        let mut level = crate::level::Level::load(&hall).unwrap();
        level.save(&lone).unwrap();
        level.objects.retain(|object| !matches!(object.kind, ObjectKind::NavigationBounds(_)));
        level.save(&bare).unwrap();
        let files = || [&hall, &lone, &bare, &navigation_file(&hall)].map(|file| std::fs::read(file).ok());
        let before = files();
        assert_eq!(build_levels::levels_with_bounds(&folder, &["Hall.level.ron".into(), "Bare.level.ron".into()]), Ok(vec!["Hall.level.ron".into()]));
        assert!(build_levels::levels_with_bounds(&folder, &["Gone.level.ron".into()]).unwrap_err().contains("Gone.level.ron couldn't be read"));

        let into = folder.join("built");
        let (results, exits) = build_levels(&folder, &["Hall.level.ron", "Lone.level.ron", "Bare.level.ron"], &into, ProjectSettings::default());
        assert_eq!(results[0], ("Hall.level.ron".into(), LevelNavigation::UpToDate), "the editor's, of the same inputs: nothing built");
        let LevelNavigation::Built { file, polygons } = &results[1].1 else { panic!("{results:?}") };
        assert_eq!((file, *polygons > 0), (&into.join("Lone.navmesh"), true));
        let built = saved::from_bytes(&std::fs::read(file).unwrap()).unwrap();
        assert!(!walkable(&built.mesh, -1.0, -1.5) && walkable(&built.mesh, -1.0, 1.0), "the wall is in it");
        assert_eq!((built.objects, built.inputs, &*built.mesh), (kept_hall.objects, kept_hall.inputs, &*kept_hall.mesh), "as the editor builds it");
        assert_eq!(results[2].1, LevelNavigation::NoBounds);
        assert_eq!(exits, [AppExit::Success]);
        assert_eq!(files(), before, "the game's own files as they were");
        assert!(!navigation_file(&lone).exists() && std::fs::read_dir(&into).unwrap().count() == 1, "only Lone's, only in the folder");

        // Kept by an engine before this one, without what it was built from: built, the
        // same mesh, nothing written.
        let _ = std::fs::remove_dir_all(&into);
        std::fs::write(navigation_file(&hall), saved::to_bytes(&saved::SavedMesh { inputs: None, ..kept_hall.clone() })).unwrap();
        let (results, _) = build_levels(&folder, &["Hall.level.ron"], &into, ProjectSettings::default());
        assert_eq!(results[0].1, LevelNavigation::SameAsKept);
        assert!(!into.exists());
        // Kept with what another version of the builder built it from: not up to date.
        let other_builder = kept_hall.inputs.map(|inputs| inputs ^ 1);
        std::fs::write(navigation_file(&hall), saved::to_bytes(&saved::SavedMesh { inputs: other_builder, ..kept_hall.clone() })).unwrap();
        let (results, _) = build_levels(&folder, &["Hall.level.ron"], &into, ProjectSettings::default());
        assert_eq!(results[0].1, LevelNavigation::SameAsKept, "built again");
        // For another walker: built again for it.
        let mut project = ProjectSettings::default();
        project.navigation.walker_radius = 0.6;
        let (results, _) = build_levels(&folder, &["Hall.level.ron"], &into, project);
        assert!(matches!(results[0].1, LevelNavigation::Built { .. }), "{results:?}");
        assert!(saved::from_bytes(&std::fs::read(into.join("Hall.navmesh")).unwrap()).unwrap().walker.walker_radius == 0.6);

        // A level that isn't there: said, and the program ends with an error.
        let (results, exits) = build_levels(&folder, &["Gone.level.ron", "Bare.level.ron"], &into, ProjectSettings::default());
        assert!(matches!(&results[0].1, LevelNavigation::Failed(why) if why.contains("couldn't be opened")), "{results:?}");
        assert_eq!(results[1].1, LevelNavigation::NoBounds, "the others still looked at");
        assert_eq!(exits, [AppExit::from_code(1)]);
        let _ = std::fs::remove_dir_all(&folder);
    }

    /// What a mesh is built from has the same fingerprint in any order, and another
    /// one for another version of the builder or other inputs.
    #[test]
    fn the_inputs_fingerprint_is_of_the_inputs_and_the_builders_version() {
        let triangle = |x: f32| [Vec3::new(x, 0.0, 0.0), Vec3::new(x + 1.0, 0.0, 0.0), Vec3::new(x, 0.0, 1.0)];
        let input = build::BuildInput { bounds: vec![bevy::math::Affine3A::IDENTITY], triangles: vec![triangle(0.0), triangle(2.0)], ..Default::default() };
        let turned = build::BuildInput { triangles: vec![triangle(2.0), triangle(0.0)], ..input.clone() };
        assert_eq!(input.fingerprint(), turned.fingerprint(), "in any order");
        assert_eq!(input.fingerprint(), input.fingerprint_by(build::NAV_BUILDER_VERSION));
        assert_ne!(input.fingerprint_by(build::NAV_BUILDER_VERSION), input.fingerprint_by(build::NAV_BUILDER_VERSION + 1), "another builder");
        let moved = build::BuildInput { triangles: vec![triangle(0.0), triangle(3.0)], ..input.clone() };
        let wider = build::BuildInput { walker: ProjectNavigation { walker_radius: 0.6, ..default() }, ..input.clone() };
        assert!(input.fingerprint() != moved.fingerprint() && input.fingerprint() != wider.fingerprint());
    }

    /// A mesh that wouldn't be the game's fails, and the program ends with an error:
    /// some of the level's files not read in time, or the game's C++ not loaded.
    #[test]
    fn a_level_whose_files_werent_read_or_a_game_whose_cpp_didnt_load_fails() {
        use build_levels::{LevelNavigation, LevelsNavigationBuild};
        let folder = folder("build_levels_unread");
        let mut level = crate::level::Level::empty("Hall");
        level.objects = vec![floor(), bounds()];
        level.save(&folder.join("Hall.level.ron")).unwrap();
        let into = folder.join("built");
        let run = |gave_up: bool, cpp: Option<crate::actor::cpp_game::CppGameError>| {
            let mut app = level_app();
            app.init_resource::<ProjectSettings>();
            stop(&mut app);
            if let Some(error) = cpp {
                app.insert_resource(crate::actor::cpp_game::CppGameLibraries(vec![Err(error)]));
            }
            app.insert_resource(LevelsNavigationBuild::new(folder.clone(), vec!["Hall.level.ron".into()], into.clone()));
            let mut faked = false;
            for _ in 0..500 {
                app.update();
                // Opened: its loading said to have given up with one of its three files.
                if gave_up && !faked && app.world().resource::<crate::level::CurrentLevel>().generation > 0 {
                    app.insert_resource(crate::level::opening::LevelLoading::given_up(2, 3));
                    faked = true;
                }
                if app.world().resource::<LevelsNavigationBuild>().is_finished() {
                    break;
                }
            }
            let results = app.world().resource::<LevelsNavigationBuild>().results().to_vec();
            (results, app.world_mut().resource_mut::<Events<AppExit>>().drain().collect::<Vec<_>>())
        };
        let (results, exits) = run(false, None);
        assert!(matches!(results[0].1, LevelNavigation::Built { .. }), "as it is: {results:?}");
        assert_eq!(exits, [AppExit::Success]);
        let (results, exits) = run(true, None);
        assert!(matches!(&results[0].1, LevelNavigation::Failed(why) if why.contains("1 of its files weren't read")), "{results:?}");
        assert_eq!(exits, [AppExit::from_code(1)]);
        let error = crate::actor::cpp_game::CppGameError {
            file: "Binaries/Hall.dll".into(),
            failure: crate::actor::cpp_game::CppGameFailure::Missing,
            message: "it isn't there".into(),
        };
        let (results, exits) = run(false, Some(error));
        assert!(matches!(&results[0].1, LevelNavigation::Failed(why) if why.contains("without the game's C++") && why.contains("it isn't there")), "{results:?}");
        assert_eq!(exits, [AppExit::from_code(1)]);
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn the_programs_arguments_name_the_folder_then_the_levels() {
        use build_levels::{LevelsNavigationBuild, BUILD_NAVIGATION_FLAG};
        let levels = vec!["levels/Hall.level.ron".to_string(), "levels/Two Words.level.ron".into()];
        let mut args = vec!["nos_game".to_string(), "--project".into(), "D:/game".into()];
        args.extend(LevelsNavigationBuild::args(std::path::Path::new("C:/temp/built"), &levels));
        args.push("--unattended".into());
        let build = LevelsNavigationBuild::in_args(&args, "D:/game/assets".into()).unwrap().unwrap();
        assert_eq!((build.into.as_path(), &build.levels, build.assets.as_path()), (std::path::Path::new("C:/temp/built"), &levels, std::path::Path::new("D:/game/assets")));
        assert!(LevelsNavigationBuild::in_args(&args[..3], "assets".into()).is_none(), "not asked");
        for few in [vec![BUILD_NAVIGATION_FLAG.to_string()], vec![BUILD_NAVIGATION_FLAG.into(), "C:/temp/built".into(), "--unattended".into()]] {
            assert!(LevelsNavigationBuild::in_args(&few, "assets".into()).unwrap().unwrap_err().contains("the folder to write into"));
        }
    }

    /// Something 1.6 m wide across the way at z -2, 2 m high, set as a Navigation
    /// Link and left out of the mesh: solid as a door, or that nothing bumps into.
    fn link_across(solid_one: bool) -> LevelObjectData {
        link_at(solid_one, Transform::from_xyz(0.0, 1.0, -2.0))
    }

    /// The same placed at `place`.
    fn link_at(solid_one: bool, place: Transform) -> LevelObjectData {
        let mut link = solid(Shape::Cuboid { size: [1.6, 2.0, 0.1] }, place);
        link.name = "Link".into();
        link.navigation_link = true;
        link.affects_navigation = false;
        if !solid_one {
            link.collision.filter = "No Collision".into();
        }
        link
    }

    fn links_reached(app: &App) -> Vec<(Entity, Entity)> {
        app.world().resource::<LinksReached>().0.clone()
    }

    fn status(app: &mut App, e: Entity) -> MoveStatus {
        ActorContext { ecs: app.world_mut(), entity: e }.nav().move_status()
    }

    #[test]
    fn a_move_tells_its_class_of_a_link_on_the_way_and_waits_there_while_paused() {
        let mut app = app();
        let link = spawn_object(app.world_mut(), &link_across(false));
        let g = goer(&mut app, &[("z", "-5.0"), ("within", "0.2"), ("pause_at_links", "true")]);
        run(&mut app, 2.0);
        assert_eq!(links_reached(&app), [(g, link)]);
        // Stopped short of it: about 0.3 m before its body (0.4 m round) would touch it.
        let z = at(&app, g).z;
        let touching = -1.95 + 0.4;
        assert!((z - (touching + LINK_AHEAD)).abs() < 0.15, "{z}");
        assert_eq!(status(&mut app, g), MoveStatus::Paused);
        // Waiting isn't being blocked.
        run(&mut app, 2.0);
        assert!(ended(&app).is_empty() && (at(&app, g).z - z).abs() < 0.02, "stood: {}", at(&app, g).z);
        let mut ctx = ActorContext { ecs: app.world_mut(), entity: g };
        assert!(ctx.nav().resume() && ctx.nav().resume(), "going on, and still on its way");
        assert_eq!(ctx.nav().move_status(), MoveStatus::Moving);
        run(&mut app, 3.0);
        assert_eq!(ended(&app), [MoveEnd::Arrived]);
        assert!(at(&app, g).z < -4.7, "{}", at(&app, g));
        assert_eq!(links_reached(&app).len(), 1, "told once");
        let mut ctx = ActorContext { ecs: app.world_mut(), entity: g };
        assert_eq!(ctx.nav().move_status(), MoveStatus::Idle);
        assert!(!ctx.nav().pause() && !ctx.nav().resume(), "no move under way");
    }

    #[test]
    fn a_class_that_doesnt_pause_goes_on_through_a_link_and_stop_ends_a_pause() {
        let mut app = app();
        let link = spawn_object(app.world_mut(), &link_across(false));
        let g = goer(&mut app, &[("z", "-5.0"), ("within", "0.2")]);
        run(&mut app, 2.5);
        assert_eq!(links_reached(&app), [(g, link)]);
        assert_eq!(ended(&app), [MoveEnd::Arrived]);
        // Paused away from any link, then stopped.
        let g = goer(&mut app, &[("z", "5.0"), ("within", "0.2")]);
        run(&mut app, 0.1);
        let mut ctx = ActorContext { ecs: app.world_mut(), entity: g };
        assert!(ctx.nav().pause());
        ctx.nav().stop();
        run(&mut app, 0.1);
        assert_eq!(ended(&app), [MoveEnd::Arrived, MoveEnd::Stopped]);
        // Paused on its way to an object that's then removed: ended as when moving.
        let target = spawn_object(app.world_mut(), &LevelObjectData::new("Target", Transform::from_xyz(5.0, 0.0, 5.0), ObjectKind::Empty));
        let g = goer(&mut app, &[("follow", "\"Target\""), ("within", "0.2")]);
        run(&mut app, 0.1);
        let mut ctx = ActorContext { ecs: app.world_mut(), entity: g };
        assert!(ctx.nav().pause());
        ctx.world().despawn(target);
        run(&mut app, 0.1);
        assert_eq!(ended(&app), [MoveEnd::Arrived, MoveEnd::Stopped, MoveEnd::Stopped]);
    }

    #[test]
    fn a_link_out_of_the_way_or_unset_isnt_told_and_links_are_set_from_code_and_saved() {
        let mut app = app();
        let link = spawn_object(app.world_mut(), &link_across(false));
        // Turned a quarter round, beside the way (a door swung open): not across it.
        let turned = Transform::from_xyz(1.3, 1.0, -3.0).with_rotation(Quat::from_rotation_y(std::f32::consts::FRAC_PI_2));
        spawn_object(app.world_mut(), &link_at(false, turned));
        let mut ctx = ActorContext { ecs: app.world_mut(), entity: link };
        assert!(ctx.nav().is_navigation_link(link));
        assert!(ctx.nav().set_navigation_link(link, false) && !ctx.nav().is_navigation_link(link));
        goer(&mut app, &[("z", "-5.0"), ("within", "0.2"), ("pause_at_links", "true")]);
        run(&mut app, 3.0);
        assert!(links_reached(&app).is_empty());
        assert_eq!(ended(&app), [MoveEnd::Arrived]);

        // Saved with the level, and read back as it is.
        let text = ron::to_string(&link_across(false)).unwrap();
        assert!(text.contains("navigation_link:true") && !ron::to_string(&wall()).unwrap().contains("navigation_link"), "{text}");
        let read: LevelObjectData = ron::from_str(&text).unwrap();
        let placed = spawn_object(app.world_mut(), &read);
        assert!(app.world().get::<NavigationLink>(placed).is_some());
        assert!(crate::level::object_data(app.world().entity(placed)).unwrap().navigation_link);
        assert!(!crate::level::object_data(app.world().entity(link)).unwrap().navigation_link, "set from code");
        app.world_mut().despawn(placed);
        let mut ctx = ActorContext { ecs: app.world_mut(), entity: link };
        assert!(!ctx.nav().set_navigation_link(placed, true) && !ctx.nav().is_navigation_link(placed), "gone");
    }

    #[test]
    fn with_bounds_a_door_left_out_of_the_mesh_is_on_the_way_and_the_class_opens_it() {
        let mut app = app();
        spawn_object(app.world_mut(), &bounds());
        // A wall across z -2 with a doorway 1.6 m wide in the middle, and a door in it.
        for x in [-4.8, 4.8] {
            spawn_object(app.world_mut(), &solid(Shape::Cuboid { size: [8.0, 2.0, 0.2] }, Transform::from_xyz(x, 1.0, -2.0)));
        }
        let door = spawn_object(app.world_mut(), &link_across(true));
        let g = goer(&mut app, &[("x", "0.5"), ("z", "-5.0"), ("within", "0.2"), ("pause_at_links", "true")]);
        app.update();
        assert_eq!(status(&mut app, g), MoveStatus::Waiting, "for the mesh");
        until_built(&mut app);
        let mut ctx = ActorContext { ecs: app.world_mut(), entity: g };
        assert_eq!(ctx.nav().links_on_path(Vec3::new(0.0, 0.0, 2.0), Vec3::new(0.0, 0.0, -5.0)), [door]);
        assert!(ctx.nav().links_on_path(Vec3::new(0.0, 0.0, 2.0), Vec3::new(3.0, 0.0, 0.0)).is_empty(), "not through it");
        assert!(ctx.nav().links_on_path(Vec3::new(0.0, 0.0, 2.0), Vec3::new(30.0, 0.0, 0.0)).is_empty(), "off the mesh");
        for _ in 0..240 {
            if !links_reached(&app).is_empty() {
                break;
            }
            app.update();
        }
        assert_eq!(links_reached(&app), [(g, door)]);
        run(&mut app, 1.5);
        assert!(ended(&app).is_empty() && at(&app, g).z > -1.5, "waits at the door: {}", at(&app, g));
        // Its class opens the door (here: takes it out of the way) and goes on.
        app.world_mut().get_mut::<Transform>(door).unwrap().translation.x = 3.0;
        let mut ctx = ActorContext { ecs: app.world_mut(), entity: g };
        assert!(ctx.nav().resume());
        run(&mut app, 3.0);
        assert_eq!(ended(&app), [MoveEnd::Arrived]);
        assert!(at(&app, g).z < -4.7, "through the doorway: {}", at(&app, g));

        // Without bounds, straight: the way asked from code too.
        let mut app = self::app();
        let link = spawn_object(app.world_mut(), &link_across(false));
        run(&mut app, 0.1);
        let mut ctx = ActorContext { ecs: app.world_mut(), entity: link };
        assert_eq!(ctx.nav().links_on_path(Vec3::ZERO, Vec3::new(0.0, 0.0, -5.0)), [link]);
        assert!(ctx.nav().links_on_path(Vec3::ZERO, Vec3::new(0.0, 0.0, 5.0)).is_empty());
    }
}
