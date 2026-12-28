//! Undo / redo.
//!
//! Nothing registers its edits here. Whenever the user isn't in the middle of
//! one (mouse button down, typing in a field), the level objects and world
//! settings are compared with the last known state, and any difference becomes
//! one undo step. Gizmo drags, Details edits, adding and deleting all work the
//! same way, and so will new tools.
//!
//! Like level files, this only covers root objects: edits to a model's
//! children can't be undone. Sequencer playback and Play mode aren't recorded, but
//! for what Keep Changes kept (`keep`), one step as play stops.

use std::collections::BTreeMap;

use bevy::{input::InputSystem, prelude::*};
use bevy_egui::{egui, EguiContexts};
use nos_engine::{
    actor::{
        cpp::{CppHotReloadReport, CppReloadOutcome},
        ActorRegistry,
    },
    bake::BakeCountdown,
    game_state::ObjectNames,
    level::{apply_object, despawn_object, object_data_named, EnvironmentData, InLevel, LevelCommandSet},
    prelude::*,
    world_rules::WorldRules,
};
use nos_engine::actor::game_classes::GameClasses;

use crate::ui::EditorState;

const MAX_STEPS: usize = 200;

pub struct HistoryPlugin;

impl Plugin for HistoryPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<EditorHistory>()
            .add_systems(
                PreUpdate,
                (read_input, update_history)
                    .chain()
                    .after(InputSystem)
                    // A save is known in its own frame: what's changed after it is unsaved.
                    .after(LevelCommandSet)
                    .run_if(in_state(EngineMode::Editing)),
            )
            .add_systems(OnExit(EngineMode::Editing), look_as_play_starts)
            .add_systems(OnExit(EngineMode::Playing), |mut h: ResMut<EditorHistory>| {
                h.ignore_changes = true;
            });
    }
}

/// An edit still going on (the mouse held) is the level's, so a step, as Play starts:
/// after it only the level as it was is looked at. Before autosave's copy
/// (`autosave`), which goes by the steps.
pub fn look_as_play_starts(world: &mut World) {
    world.resource_mut::<EditorHistory>().look_now = true;
    update_history(world);
}

/// Identifies an object across delete + undo, where its `Entity` changes.
#[derive(Component, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
struct HistoryId(u64);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum HistoryRequest {
    Undo,
    Redo,
}

#[derive(Clone, Debug, PartialEq)]
struct Change<T> {
    before: T,
    after: T,
}

impl<T> Change<T> {
    fn target(&self, request: HistoryRequest) -> &T {
        match request {
            HistoryRequest::Undo => &self.before,
            HistoryRequest::Redo => &self.after,
        }
    }
}

#[derive(Debug)]
struct Step {
    id: u64,
    label: String,
    /// `None` = the object doesn't exist on that side of the step.
    objects: Vec<(HistoryId, Change<Option<LevelObjectData>>)>,
    environment: Option<Change<EnvironmentData>>,
    /// Level Settings > World.
    world: Option<Change<WorldRules>>,
    /// Level Settings > Game.
    game: Option<Change<GameClasses>>,
    folders: Option<Change<LevelFolders>>,
    /// The light is baked again after it's undone or redone.
    bakes: bool,
}

struct Snapshot {
    objects: BTreeMap<HistoryId, LevelObjectData>,
    environment: EnvironmentData,
    world: WorldRules,
    game: GameClasses,
    folders: LevelFolders,
}

#[derive(Default)]
struct Ids {
    next: u64,
    /// Where each object was in the list, to put it back there.
    order: BTreeMap<HistoryId, ListOrder>,
}

#[derive(Resource, Default)]
pub struct EditorHistory {
    /// Set by the menu or hotkeys, handled next frame.
    pub request: Option<HistoryRequest>,
    undo: Vec<Step>,
    redo: Vec<Step>,
    baseline: Option<Snapshot>,
    ids: Ids,
    generation: u32,
    /// The user is mid-edit; wait so a whole drag becomes one step.
    busy: bool,
    /// Something other than the user changed objects; don't record it.
    ignore_changes: bool,
    /// The sequencer posed objects since the last run.
    posed: bool,
    /// How many times the sequencer had posed them at the last run (`ActiveSequence::poses`).
    poses: u32,
    next_step: u64,
    /// The state from before the first step that can still be undone.
    base: u64,
    /// The step after which the level was saved or opened.
    saved: u64,
    /// `CurrentLevel::saves` at that time.
    saves: u32,
    /// Look for changes now, even in the middle of an edit.
    pub look_now: bool,
    /// The level opened now has changes its file doesn't have.
    pub opens_unsaved: bool,
}

impl EditorHistory {
    /// A step as one done in the level, for other modules' tests.
    #[cfg(test)]
    pub fn add_step(&mut self, label: &str) {
        self.next_step += 1;
        self.undo.push(Step { id: self.next_step, label: label.into(), objects: Vec::new(), environment: None, world: None, game: None, folders: None, bakes: false });
    }

    /// What the next undo / redo would affect, e.g. "Move TV".
    pub fn next_label(&self, request: HistoryRequest) -> Option<&str> {
        let stack = match request {
            HistoryRequest::Undo => &self.undo,
            HistoryRequest::Redo => &self.redo,
        };
        stack.last().map(|s| s.label.as_str())
    }

    /// Whether the level differs from its file. Undoing back to what was saved
    /// counts as saved.
    pub fn unsaved(&self) -> bool {
        self.step() != self.saved
    }

    /// Which state the level is in: the last step done.
    pub fn step(&self) -> u64 {
        self.undo.last().map_or(self.base, |step| step.id)
    }

    pub fn busy(&self) -> bool {
        self.busy
    }

    /// "Don't save": what changed may be lost.
    pub fn forget_changes(&mut self) {
        self.saved = self.step();
    }

    fn new_id(&mut self) -> u64 {
        self.next_step += 1;
        self.next_step
    }

    /// Changes every remembered object, without that becoming a step.
    pub fn for_each_object(&mut self, mut change: impl FnMut(&mut LevelObjectData)) {
        for step in self.undo.iter_mut().chain(&mut self.redo) {
            for (_, Change { before, after }) in &mut step.objects {
                before.iter_mut().chain(after).for_each(&mut change);
            }
        }
        if let Some(baseline) = &mut self.baseline {
            baseline.objects.values_mut().for_each(change);
        }
    }
}

/// After a Hot Reload, the objects the undo history remembers lose the fields
/// their classes lost, as the placed ones did ([`ActorClass::fit`](nos_engine::actor::ActorClass::fit)), without
/// that being a step: the history and what's unsaved stay as they were, and
/// undoing never brings back a field its class no longer has. Runs after the
/// reload (`PostUpdate`) and before the history next looks for changes.
pub fn follow_hot_reload(
    mut reports: EventReader<CppHotReloadReport>,
    registry: Option<Res<ActorRegistry>>,
    mut history: ResMut<EditorHistory>,
) {
    for report in reports.read() {
        let (CppReloadOutcome::Reloaded { classes, .. }, Some(registry)) = (&report.outcome, &registry) else { continue };
        history.for_each_object(|object| {
            // Its own class, and its components' (`LevelObjectData::components`).
            let components = object.components.iter_mut().filter_map(|c| c.actor.as_mut());
            for actor in object.actor.iter_mut().chain(components).filter(|actor| classes.contains(&actor.class)) {
                if let Some(class) = registry.0.get(&actor.class) {
                    class.fit(actor);
                }
            }
        });
    }
}

/// Builds an object again from `data` where [`apply_object`] can't change it in
/// place (another model file), keeping its undo steps and its place in the
/// Outliner, and what's attached to it. Gives the new entity.
pub fn rebuild_object(world: &mut World, entity: Entity, data: &LevelObjectData) -> Entity {
    let id = world.get::<HistoryId>(entity).copied();
    let order = world.get::<ListOrder>(entity).copied();
    despawn_object(world, entity, false);
    if let Some(mut state) = world.get_resource_mut::<EditorState>() {
        state.selected.remove(entity);
    }
    let new = spawn_object(world, data);
    if let Some(id) = id {
        world.entity_mut(new).insert(id);
    }
    if let Some(order) = order {
        world.entity_mut(new).insert(order);
    }
    // A fresh mesh has no baked lighting yet.
    if let (true, Some(mut bake)) = (data.static_geometry, world.get_resource_mut::<BakeCountdown>()) {
        bake.0 = Some(3);
    }
    new
}

fn read_input(
    mouse: Res<ButtonInput<MouseButton>>,
    mut contexts: EguiContexts,
    mut history: ResMut<EditorHistory>,
) {
    let ctx = contexts.try_ctx_mut();
    history.busy = ctx.is_some_and(|c| is_busy(c)) || mouse.get_pressed().next().is_some();
    // Ctrl+Z and Ctrl+Y are Edit > Undo and Redo (`menu::menu_shortcuts`).
}

/// Whether the user is in the middle of an edit as egui sees it: typing in a
/// field. (A colour being picked doesn't hold the history: it's seen as it was
/// until OK, `take_snapshot`.)
fn is_busy(ctx: &egui::Context) -> bool {
    ctx.wants_keyboard_input()
}

/// Does `change` to the level as one undo step called `label`, whatever else
/// changed before it or will in this frame: for Keep Changes as play stops, when
/// what play changed isn't an edit. The light baked into what it changes is baked
/// again, also as the step is undone or redone.
pub fn change_as_one_step(world: &mut World, label: &str, change: impl FnOnce(&mut World)) {
    world.resource_scope(|world, mut history: Mut<EditorHistory>| {
        follow_level(world, &mut history);
        // Compared with how the level is now, not with what was last seen.
        history.baseline = Some(take_snapshot(world, &mut history.ids));
    });
    change(world);
    world.resource_scope(|world, mut history: Mut<EditorHistory>| {
        if record_changes(world, &mut history, Some(label)) {
            let Some(step) = history.undo.last_mut() else { return };
            step.bakes = step.objects.iter().any(|(_, c)| changes_baked_light(c));
            if step.bakes {
                bake_soon(world);
            }
        }
        // What else changes before the history looks again isn't an edit.
        history.ignore_changes = true;
    });
}

/// Bakes the light once what changed is in its place, if nothing waits longer.
fn bake_soon(world: &mut World) {
    let mut countdown = world.resource_mut::<BakeCountdown>();
    countdown.0 = Some(countdown.0.map_or(3, |frames| frames.max(3)));
}

/// Whether the light baked into the level is another one after the change: of a
/// static object or a baked light, what the bake looks at.
fn changes_baked_light(change: &Change<Option<LevelObjectData>>) -> bool {
    let baked = |object: &LevelObjectData| {
        let lamp = match object.kind {
            ObjectKind::PointLight { mode, .. } | ObjectKind::SpotLight { mode, .. } => mode != LightMobility::Dynamic,
            // Baked into static objects per vertex.
            ObjectKind::DirectionalLight(_) | ObjectKind::AmbientLight(_) => true,
            _ => false,
        };
        lamp || object.static_geometry
    };
    let (Some(a), Some(b)) = (&change.before, &change.after) else { return true };
    let same = a.transform == b.transform
        && a.kind == b.kind
        && a.static_geometry == b.static_geometry
        && a.look == b.look
        && a.casts_shadow == b.casts_shadow
        && a.light_groups == b.light_groups
        && a.copies == b.copies;
    !same && (baked(a) || baked(b))
}

/// Starts anew if a different level was opened: old steps no longer apply.
fn follow_level(world: &World, history: &mut EditorHistory) {
    let current = world.resource::<CurrentLevel>();
    if current.generation == history.generation {
        return;
    }
    history.generation = current.generation;
    history.undo.clear();
    history.redo.clear();
    history.baseline = None;
    history.request = None;
    history.base = history.new_id();
    // 0 is never the id of a step.
    let unsaved = std::mem::take(&mut history.opens_unsaved);
    history.saved = if unsaved { 0 } else { history.base };
    history.saves = current.saves;
}

pub(crate) fn update_history(world: &mut World) {
    world.resource_scope(|world, mut history: Mut<EditorHistory>| {
        let history = &mut *history;
        follow_level(world, history);
        let saves = world.resource::<CurrentLevel>().saves;
        let just_saved = std::mem::replace(&mut history.saves, saves) != saves;
        let look_now = std::mem::take(&mut history.look_now) || just_saved;

        // The sequencer poses objects later this frame (in `Update`), so what
        // it changes shows up, and is ignored, on the next run.
        // (Also when it was told to and did so between two runs: a time put from a
        // screenshot's flag or a shortcut.)
        let sequence = world.resource::<ActiveSequence>();
        let (animating, poses) = (sequence.playing || sequence.scrubbed, sequence.poses);
        if std::mem::take(&mut history.ignore_changes) {
            history.baseline = None;
        }
        let posed_since = std::mem::replace(&mut history.poses, poses) != poses;
        if std::mem::replace(&mut history.posed, animating) || posed_since {
            accept_sequence_pose(world, history);
        }

        let request = history.request.take();
        if history.busy && !look_now && request.is_none() && history.baseline.is_some() {
            return;
        }
        record_changes(world, history, None);
        if just_saved {
            history.saved = history.step();
        }
        if let Some(request) = request {
            apply_step(world, history, request);
        }
    });
}

/// Takes over the transforms the sequencer set, so they aren't mistaken for
/// edits. Anything else that changed meanwhile is still the user's doing.
fn accept_sequence_pose(world: &mut World, history: &mut EditorHistory) {
    let Some(baseline) = &mut history.baseline else {
        return;
    };
    let mut query = world.query::<(&HistoryId, &Name, &Transform)>();
    let tracks = &world.resource::<ActiveSequence>().sequence.tracks;
    for (id, name, transform) in query.iter(world) {
        let is_animated = tracks.iter().any(|track| {
            track.target_id.is_none() && track.target.last().is_some_and(|t| t == name.as_str())
        });
        if let Some(object) = baseline.objects.get_mut(id).filter(|_| is_animated) {
            object.transform = transform.into();
        }
    }
}

/// The level as it is, but for a colour being picked (`colour_picker`), seen
/// as it was until OK: so an edit made while picking is a step of its own, the
/// pick one step on OK and none on Cancel.
fn take_snapshot(world: &mut World, ids: &mut Ids) -> Snapshot {
    let folders = world.get_resource::<LevelFolders>().cloned().unwrap_or_default();
    let picked = world.get_resource::<crate::colour_picker::PickedNow>().and_then(|p| p.0.clone());
    let mut query = world
        .query_filtered::<(Entity, Option<&HistoryId>), InLevel>();
    let found: Vec<_> = query.iter(world).map(|(e, id)| (e, id.copied())).collect();
    // What game components name by name, so a step puts back what an object named even
    // where that one was deleted and comes back.
    let names = ObjectNames::of_level(world);
    let mut objects = BTreeMap::new();
    for (entity, id) in found {
        let id = id.unwrap_or_else(|| {
            let id = HistoryId(ids.next);
            ids.next += 1;
            world.entity_mut(entity).insert(id);
            id
        });
        if let Some(order) = world.get::<ListOrder>(entity) {
            ids.order.insert(id, *order);
        }
        if let Some(mut data) = object_data_named(world.entity(entity), &names) {
            if let Some(picked) = &picked {
                picked.without_pick(entity, &mut data);
            }
            objects.insert(id, data);
        }
    }
    let environment = world.resource::<NosEnvironment>().clone();
    Snapshot {
        objects,
        environment: (&environment).into(),
        world: world.get_resource::<WorldRules>().copied().unwrap_or_default(),
        game: world.get_resource::<GameClasses>().cloned().unwrap_or_default(),
        folders,
    }
}

/// Turns everything that changed since the last call into one undo step, called
/// `label` or else by what changed; false if nothing did.
fn record_changes(world: &mut World, history: &mut EditorHistory, label: Option<&str>) -> bool {
    let now = take_snapshot(world, &mut history.ids);
    let Some(old) = history.baseline.take() else {
        history.baseline = Some(now);
        return false;
    };

    let mut objects = Vec::new();
    for (id, before) in &old.objects {
        let after = now.objects.get(id);
        if after != Some(before) {
            objects.push((
                *id,
                Change {
                    before: Some(before.clone()),
                    after: after.cloned(),
                },
            ));
        }
    }
    for (id, after) in &now.objects {
        if !old.objects.contains_key(id) {
            objects.push((
                *id,
                Change {
                    before: None,
                    after: Some(after.clone()),
                },
            ));
        }
    }
    let environment = (old.environment != now.environment).then(|| Change {
        before: old.environment,
        after: now.environment.clone(),
    });
    let rules = (old.world != now.world).then(|| Change { before: old.world, after: now.world });
    let game = (old.game != now.game).then(|| Change { before: old.game, after: now.game.clone() });
    let folders = (old.folders != now.folders).then(|| Change {
        before: old.folders,
        after: now.folders.clone(),
    });
    history.baseline = Some(now);

    if objects.is_empty() && environment.is_none() && rules.is_none() && game.is_none() && folders.is_none() {
        return false;
    }
    let label = match (label, &folders) {
        (Some(label), _) => label.to_owned(),
        (None, Some(_)) => "Change folders".into(),
        (None, None) => step_label(&objects),
    };
    debug!("Undo step: {label}");
    history.redo.clear();
    let id = history.new_id();
    history.undo.push(Step {
        id,
        label,
        objects,
        environment,
        world: rules,
        game,
        folders,
        bakes: false,
    });
    if history.undo.len() > MAX_STEPS {
        history.base = history.undo.remove(0).id;
    }
    true
}

fn step_label(objects: &[(HistoryId, Change<Option<LevelObjectData>>)]) -> String {
    match objects {
        [] => "Level Settings".into(),
        [(_, change)] => match (&change.before, &change.after) {
            (None, Some(o)) => format!("Add {}", o.name),
            (Some(o), None) => format!("Delete {}", o.name),
            (Some(a), Some(b)) if a.name != b.name => format!("Rename {}", a.name),
            (Some(a), Some(b)) if a.folder != b.folder => match b.folder.as_str() {
                "" => format!("Move {} out of its folder", b.name),
                folder => format!("Move {} to {folder}", b.name),
            },
            (Some(a), Some(b)) if a.transform != b.transform => format!("Move {}", b.name),
            (Some(a), Some(b)) if a.hidden_in_editor != b.hidden_in_editor => {
                format!("{} {}", if b.hidden_in_editor { "Hide" } else { "Show" }, b.name)
            }
            (Some(a), Some(b)) if a.locked != b.locked => {
                format!("{} {}", if b.locked { "Lock" } else { "Unlock" }, b.name)
            }
            (_, Some(o)) => format!("Edit {}", o.name),
            (None, None) => "Edit".into(),
        },
        many => {
            let verb = if many.iter().all(|(_, c)| c.before.is_none()) {
                "Add"
            } else if many.iter().all(|(_, c)| c.after.is_none()) {
                "Delete"
            } else {
                "Edit"
            };
            format!("{verb} {} objects", many.len())
        }
    }
}

fn apply_step(world: &mut World, history: &mut EditorHistory, request: HistoryRequest) {
    let (verb, step) = match request {
        HistoryRequest::Undo => ("Undo", history.undo.pop()),
        HistoryRequest::Redo => ("Redo", history.redo.pop()),
    };
    let Some(step) = step else {
        world.resource_mut::<EditorState>().toasts.info(format!("Nothing to {}", verb.to_lowercase()));
        return;
    };

    if let Some(change) = &step.environment {
        change.target(request).put_into(&mut world.resource_mut::<NosEnvironment>());
    }
    if let Some(change) = &step.world {
        world.insert_resource(*change.target(request));
    }
    if let Some(change) = &step.game {
        world.insert_resource(change.target(request).clone());
    }

    if let Some(change) = &step.folders {
        world.insert_resource(change.target(request).clone());
    }

    let entities: BTreeMap<HistoryId, Entity> = world
        .query::<(&HistoryId, Entity)>()
        .iter(world)
        .map(|(id, e)| (*id, e))
        .collect();
    let mut rebake = step.bakes;
    let mut returned = Vec::new();
    for (id, change) in &step.objects {
        let existing = entities.get(id).copied();
        let Some(data) = change.target(request) else {
            if let Some(e) = existing {
                despawn_object(world, e, true);
                world.resource_mut::<EditorState>().selected.remove(e);
            }
            continue;
        };
        if existing.is_some_and(|e| apply_object(world, e, data)) {
            continue;
        }
        // Deleted (or has to be rebuilt): spawn it again under the same id.
        if let Some(e) = existing {
            despawn_object(world, e, false);
        }
        let e = spawn_object(world, data);
        world.entity_mut(e).insert(*id);
        if let Some(order) = history.ids.order.get(id) {
            world.entity_mut(e).insert(*order);
        }
        returned.push(e);
        // A fresh mesh has no baked lighting yet.
        rebake |= data.static_geometry;
    }
    if !returned.is_empty() {
        world.resource_mut::<EditorState>().selected.set(returned);
    }
    if rebake {
        bake_soon(world);
    }

    world.resource_mut::<EditorState>().toasts.info(format!("{verb}: {}", step.label));
    match request {
        HistoryRequest::Undo => history.redo.push(step),
        HistoryRequest::Redo => history.undo.push(step),
    }
    // What we just did isn't a new edit.
    history.baseline = Some(take_snapshot(world, &mut history.ids));
}

#[cfg(test)]
mod tests {
    use nos_engine::level::object_data;

    use super::*;

    fn test_world() -> World {
        let mut world = World::new();
        world.init_resource::<EditorHistory>();
        world.init_resource::<EditorState>();
        world.init_resource::<CurrentLevel>();
        world.init_resource::<ActiveSequence>();
        world.init_resource::<NosEnvironment>();
        world.init_resource::<BakeCountdown>();
        world.init_resource::<Assets<Mesh>>();
        world.init_resource::<Assets<Image>>();
        world.init_resource::<Assets<NosMaterial>>();
        world
    }

    fn cube() -> LevelObjectData {
        let kind = ObjectKind::Primitive {
            shape: Shape::Cuboid { size: [1.0; 3] },
            color: [1.0; 4],
            texture: None,
            vertex_color_is_lighting: true,
            glow: false,
            glow_brightness: 1.0,
        };
        LevelObjectData::new("Cube", Transform::IDENTITY, kind).with_static()
    }

    fn request(world: &mut World, request: HistoryRequest) {
        world.resource_mut::<EditorHistory>().request = Some(request);
        update_history(world);
    }
    fn undo(world: &mut World) {
        request(world, HistoryRequest::Undo);
    }
    fn redo(world: &mut World) {
        request(world, HistoryRequest::Redo);
    }
    fn steps(world: &World) -> (usize, usize) {
        let h = world.resource::<EditorHistory>();
        (h.undo.len(), h.redo.len())
    }
    fn objects(world: &mut World) -> Vec<LevelObjectData> {
        nos_engine::level::collect_level(world, "test").objects
    }
    fn set_x(world: &mut World, e: Entity, x: f32) {
        world.get_mut::<Transform>(e).unwrap().translation.x = x;
    }

    /// A Rust class, as a reloaded C++ one would be left in the registry.
    #[derive(Component, Default, serde::Serialize, serde::Deserialize, nos_engine::actor::ClassFields)]
    #[serde(default)]
    struct Lamp {
        brightness: f32,
    }

    impl nos_engine::actor::Actor for Lamp {}

    #[test]
    fn a_hot_reload_changes_what_the_history_remembers_without_a_step() {
        use bevy::ecs::system::RunSystemOnce;
        use nos_engine::actor::{ActorAppExt, ActorData};
        let mut world = test_world();
        let mut app = App::new();
        app.add_actor::<Lamp>();
        world.insert_resource(app.world_mut().remove_resource::<ActorRegistry>().unwrap());
        world.init_resource::<Events<CppHotReloadReport>>();
        update_history(&mut world);
        let mut actor = ActorData::new("Lamp");
        actor.set("brightness", "2.0").unwrap();
        actor.set("flicker", "true").unwrap();
        let e = spawn_object(&mut world, &cube().with_actor(actor));
        update_history(&mut world);
        set_x(&mut world, e, 3.0);
        update_history(&mut world);
        let unsaved = world.resource::<EditorHistory>().unsaved();
        assert_eq!(steps(&world), (2, 0));

        // The class lost `flicker`: the engine took it off the placed object and said so.
        world.get_mut::<ActorData>(e).unwrap().fields.remove("flicker");
        let outcome = CppReloadOutcome::Reloaded {
            classes: vec!["Lamp".into()],
            note: None,
            fields_gone: vec!["Lamp.flicker".into()],
            classes_gone: vec![],
            data_kinds: vec![],
            data_kinds_gone: vec![],
            left_out: vec![],
        };
        world.send_event(CppHotReloadReport { file: "Game.dll".into(), by_hand: false, outcome });
        world.run_system_once(follow_hot_reload).unwrap();
        update_history(&mut world);
        assert_eq!(steps(&world), (2, 0), "not a step");
        assert_eq!(world.resource::<EditorHistory>().unsaved(), unsaved, "unsaved as it was");
        undo(&mut world);
        let fields = |world: &mut World| objects(world)[0].actor.as_ref().unwrap().fields.keys().cloned().collect::<Vec<_>>();
        assert_eq!(objects(&mut world)[0].transform.translation[0], 0.0, "the move undone");
        assert_eq!(fields(&mut world), ["brightness"], "and the field the class lost not back");
        redo(&mut world);
        assert_eq!(fields(&mut world), ["brightness"]);
    }

    #[test]
    fn add_move_delete_round_trip() {
        let mut world = test_world();
        update_history(&mut world);
        let e = spawn_object(&mut world, &cube());
        update_history(&mut world);
        set_x(&mut world, e, 5.0);
        update_history(&mut world);
        let moved = objects(&mut world);
        world.entity_mut(e).despawn();
        update_history(&mut world);
        update_history(&mut world); // idle frames add nothing
        assert_eq!(steps(&world), (3, 0));

        undo(&mut world); // delete: comes back as a new entity, and re-bakes
        assert_eq!(objects(&mut world), moved);
        assert!(world.resource::<BakeCountdown>().0.is_some());
        undo(&mut world); // move: still finds the respawned object
        assert_eq!(objects(&mut world), vec![cube()]);
        undo(&mut world); // add
        assert!(objects(&mut world).is_empty());
        assert_eq!(world.resource::<EditorState>().selected.main(), None);
        undo(&mut world); // nothing left
        assert_eq!(steps(&world), (0, 3));

        redo(&mut world);
        redo(&mut world);
        assert_eq!(objects(&mut world), moved);
        redo(&mut world);
        assert!(objects(&mut world).is_empty());
        assert_eq!(steps(&world), (3, 0));
    }

    #[test]
    fn knows_when_there_is_something_to_save() {
        let mut world = test_world();
        update_history(&mut world);
        let unsaved = |world: &World| world.resource::<EditorHistory>().unsaved();
        assert!(!unsaved(&world));
        let e = spawn_object(&mut world, &cube());
        update_history(&mut world);
        assert!(unsaved(&world));
        world.resource_mut::<CurrentLevel>().saves += 1;
        update_history(&mut world);
        assert!(!unsaved(&world));

        // Back to what was saved is saved, on both sides.
        world.entity_mut(e).insert(Locked);
        update_history(&mut world);
        assert!(unsaved(&world));
        undo(&mut world);
        assert!(!unsaved(&world));
        assert!(world.get::<Locked>(e).is_none());
        undo(&mut world);
        assert!(unsaved(&world));

        // Even when so many steps followed that the oldest are gone.
        redo(&mut world);
        let e = world.query_filtered::<Entity, With<LevelObject>>().single(&world).unwrap();
        for x in 1..=MAX_STEPS + 5 {
            set_x(&mut world, e, x as f32);
            update_history(&mut world);
        }
        for _ in 0..MAX_STEPS + 5 {
            undo(&mut world);
        }
        assert!(unsaved(&world));

        // In the middle of typing: only when asked to look.
        world.resource_mut::<CurrentLevel>().saves += 1;
        update_history(&mut world);
        world.resource_mut::<EditorHistory>().busy = true;
        set_x(&mut world, e, -1.0);
        update_history(&mut world);
        assert!(!unsaved(&world));
        world.resource_mut::<EditorHistory>().look_now = true;
        update_history(&mut world);
        assert!(unsaved(&world));
    }

    #[test]
    fn components_added_changed_and_removed_are_undone() {
        use nos_engine::level::ObjectComponentData;
        let mut world = test_world();
        let e = spawn_object(&mut world, &cube());
        update_history(&mut world);
        let mut data = object_data(world.entity(e)).unwrap();
        data.components.push(ObjectComponentData::new("Collision Volume", "Near").unwrap());
        assert!(nos_engine::level::apply_object(&mut world, e, &data));
        update_history(&mut world);
        data.components[0].transform.translation = [0.0, 2.0, 0.0];
        assert!(nos_engine::level::apply_object(&mut world, e, &data));
        update_history(&mut world);
        undo(&mut world);
        let now = |world: &mut World| objects(world)[0].components.clone();
        assert_eq!(now(&mut world)[0].transform.translation, [0.0; 3], "moved back");
        undo(&mut world);
        assert!(now(&mut world).is_empty(), "gone again");
        redo(&mut world);
        redo(&mut world);
        assert_eq!(now(&mut world), data.components);
        let e = world.query_filtered::<Entity, With<LevelObject>>().single(&world).unwrap();
        assert_eq!(nos_engine::level::components::component_entities(&world, e).len(), 1, "built as it says");
    }

    #[test]
    fn undo_puts_objects_back_in_their_folder_and_place() {
        let mut world = test_world();
        let lamp = |name: &str| LevelObjectData { name: name.into(), ..cube() }.in_folder("Kitchen");
        let ids = ["A", "B", "C"].map(|name| spawn_object(&mut world, &lamp(name)));
        update_history(&mut world);
        let before = objects(&mut world);
        world.entity_mut(ids[1]).despawn();
        update_history(&mut world);
        // Something that takes the freed place in memory.
        spawn_object(&mut world, &lamp("D"));
        update_history(&mut world);
        undo(&mut world);
        undo(&mut world);
        assert_eq!(objects(&mut world), before);

        // Folders themselves are undone too.
        world.insert_resource(LevelFolders(vec!["Attic".into()]));
        update_history(&mut world);
        undo(&mut world);
        assert!(world.resource::<LevelFolders>().0.is_empty());
        redo(&mut world);
        assert_eq!(world.resource::<LevelFolders>().0, ["Attic"]);
    }

    #[test]
    fn a_drag_is_one_step_and_a_new_edit_clears_redo() {
        let mut world = test_world();
        let e = spawn_object(&mut world, &cube());
        update_history(&mut world);
        world.resource_mut::<EditorHistory>().busy = true;
        for x in 1..10 {
            set_x(&mut world, e, x as f32);
            update_history(&mut world);
        }
        world.resource_mut::<EditorHistory>().busy = false;
        update_history(&mut world);
        assert_eq!(steps(&world), (1, 0));

        undo(&mut world);
        assert_eq!(objects(&mut world), vec![cube()]);
        assert!(world.get_entity(e).is_ok(), "moved in place, not respawned");
        set_x(&mut world, e, 2.0);
        update_history(&mut world);
        assert_eq!(steps(&world), (1, 0));
    }

    #[test]
    fn details_edits_and_world_settings() {
        let mut world = test_world();
        let light = ObjectKind::PointLight {
            color: [1.0, 0.5, 0.2],
            intensity: 1.5,
            range: 8.0,
            mode: LightMobility::Dynamic,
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
        let data = LevelObjectData::new("Lamp", Transform::IDENTITY, light);
        let e = spawn_object(&mut world, &data);
        update_history(&mut world);
        world.get_mut::<NosPointLight>(e).unwrap().intensity = 4.0;
        update_history(&mut world);
        world.entity_mut(e).insert((StaticGeometry, BlobShadow::default()));
        update_history(&mut world);
        let wind = world.resource::<NosEnvironment>().wind.strength;
        world.resource_mut::<NosEnvironment>().wind.strength = wind + 1.0;
        update_history(&mut world);
        // What the level's objects give it isn't a Level Settings edit.
        world.resource_mut::<NosEnvironment>().fog_end += 3.0;
        let placed = world.resource::<NosEnvironment>().fog_end;
        update_history(&mut world);
        assert_eq!(steps(&world), (3, 0));

        undo(&mut world);
        assert_eq!(world.resource::<NosEnvironment>().wind.strength, wind);
        assert_eq!(world.resource::<NosEnvironment>().fog_end, placed, "kept");
        undo(&mut world);
        undo(&mut world);
        assert_eq!(objects(&mut world), vec![data]);
        assert_eq!(steps(&world), (0, 3));
    }

    #[test]
    fn level_settings_world_rules_are_undone_and_redone() {
        use nos_engine::world_rules::WorldRules;
        let mut world = test_world();
        update_history(&mut world);
        world.insert_resource(WorldRules { kill_height: Some(-20.0), ..default() });
        update_history(&mut world);
        world.resource_mut::<WorldRules>().time_scale = 0.5;
        update_history(&mut world);
        assert_eq!(steps(&world), (2, 0));
        assert_eq!(world.resource::<EditorHistory>().undo.last().unwrap().label, "Level Settings");

        undo(&mut world);
        assert_eq!(*world.resource::<WorldRules>(), WorldRules { kill_height: Some(-20.0), ..default() });
        undo(&mut world);
        assert_eq!(*world.resource::<WorldRules>(), WorldRules::default());
        redo(&mut world);
        redo(&mut world);
        assert_eq!(world.resource::<WorldRules>().time_scale, 0.5);
    }

    #[test]
    fn level_settings_game_classes_are_undone_and_redone() {
        let mut world = test_world();
        update_history(&mut world);
        let hud = GameClasses { hud_class: Some("Hud".into()), ..default() };
        world.insert_resource(hud.clone());
        update_history(&mut world);
        world.resource_mut::<GameClasses>().player_class = Some(String::new());
        update_history(&mut world);
        assert_eq!(steps(&world), (2, 0));
        assert_eq!(world.resource::<EditorHistory>().undo.last().unwrap().label, "Level Settings");

        undo(&mut world);
        assert_eq!(*world.resource::<GameClasses>(), hud);
        undo(&mut world);
        assert!(world.resource::<GameClasses>().is_default());
        redo(&mut world);
        redo(&mut world);
        assert_eq!(world.resource::<GameClasses>().player_class.as_deref(), Some(""));
    }

    /// A level whose World values aren't numbers is opened with them made good,
    /// so Level Settings shown frame after frame changes nothing (NaN never
    /// equals itself: it would be a step each frame).
    #[test]
    fn a_level_with_world_values_that_arent_numbers_adds_no_steps() {
        use nos_engine::{level::{replace_level, Level}, world_rules::WorldRules};
        let mut world = test_world();
        let mut level = Level { objects: Vec::new(), ..Level::empty("Odd") };
        level.world = WorldRules { gravity: Some(f32::NAN), kill_height: Some(f32::NAN), time_scale: f32::NAN };
        replace_level(&mut world, &level);
        update_history(&mut world);
        for _ in 0..3 {
            let rules = world.get_resource::<WorldRules>().copied().unwrap_or_default();
            let edited = rules;
            assert!(edited == rules, "as Level Settings compares what it shows: {rules:?}");
            update_history(&mut world);
        }
        assert_eq!(steps(&world), (0, 0));
    }

    /// The colour picker on a lamp's colour, as the editor runs it: the row
    /// sets the colour (`frame`), the history looks each frame, and the picker
    /// ends after the panels (`end_frame`, `colour_picker::end_now`).
    struct Picking {
        world: World,
        ctx: egui::Context,
        lamp: Entity,
        data: LevelObjectData,
    }

    impl Picking {
        fn new() -> Self {
            let mut world = test_world();
            let light = ObjectKind::PointLight {
                color: [1.0, 0.5, 0.2],
                intensity: 1.5,
                range: 8.0,
                mode: LightMobility::Dynamic,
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
            let data = LevelObjectData::new("Lamp", Transform::IDENTITY, light);
            let lamp = spawn_object(&mut world, &data);
            world.resource_mut::<EditorState>().selected.set([lamp]);
            update_history(&mut world);
            Self { world, ctx: egui::Context::default(), lamp, data }
        }

        fn open(&mut self) {
            use crate::colour_picker::{self, ColourPick, Owner, Restore};
            let mut pick = ColourPick::new(egui::Id::new("light_colour"), &[1.0, 0.5, 0.2], false, egui::Pos2::ZERO);
            pick.owner = Some(Owner::Object(self.lamp));
            pick.restore = Some(Restore::objects([(self.lamp, object_data(self.world.entity(self.lamp)).unwrap())]));
            colour_picker::store(&self.ctx, Some(pick));
            self.end_frame();
        }

        fn colour(&self) -> [f32; 3] {
            match object_data(self.world.entity(self.lamp)).unwrap().kind {
                ObjectKind::PointLight { color, .. } => color,
                other => panic!("{other:?}"),
            }
        }

        /// A frame: the history looks, then the row shows `colour` (Details
        /// noting it as the picker's).
        fn frame(&mut self, colour: Option<[f32; 3]>) {
            use crate::colour_picker;
            self.world.resource_mut::<EditorHistory>().busy = is_busy(&self.ctx);
            update_history(&mut self.world);
            // Its row is drawn.
            let mut pick = colour_picker::current(&self.ctx);
            if let Some(on) = pick.as_mut() {
                on.shown = true;
            }
            colour_picker::store(&self.ctx, pick);
            if let Some(colour) = colour {
                let before = object_data(self.world.entity(self.lamp)).unwrap();
                let mut after = before.clone();
                if let ObjectKind::PointLight { color, .. } = &mut after.kind {
                    *color = colour;
                }
                let mut pick = colour_picker::current(&self.ctx);
                let on = pick.as_mut().unwrap();
                on.set_rgb(colour);
                on.wrote = true;
                colour_picker::store(&self.ctx, pick);
                colour_picker::follow(&self.ctx, self.lamp, &before, &after, false);
                apply_object(&mut self.world, self.lamp, &after);
            }
            self.end_frame();
        }

        /// After the panels: the picker ends if it's done.
        fn end_frame(&mut self) {
            let then = self.world.resource_mut::<EditorState>().colour_picker.then.take();
            let main = self.world.resource::<EditorState>().selected.main();
            let leaving = self.world.resource::<EditorState>().leaving.is_some();
            let (status, ended) = crate::colour_picker::end_now(&self.ctx, then, leaving, main, [false, false], 0);
            self.note(status);
            if let Some(ended) = ended {
                ended.apply(&mut self.world);
            }
        }

        /// What `end_colour_picker` notes for the next frame.
        fn note(&mut self, status: crate::colour_picker::Status) {
            self.world.resource_mut::<EditorState>().colour_picker = status;
            let picked = crate::colour_picker::current(&self.ctx).and_then(|p| p.restore);
            self.world.insert_resource(crate::colour_picker::PickedNow(picked));
        }

        fn x(&self) -> f32 {
            self.world.get::<Transform>(self.lamp).unwrap().translation.x
        }

        /// OK or Cancel clicked, with the row drawn.
        fn end(&mut self, how: crate::colour_picker::End) {
            let mut pick = crate::colour_picker::current(&self.ctx);
            pick.as_mut().unwrap().end = Some(how);
            crate::colour_picker::store(&self.ctx, pick);
            self.frame(None);
        }

        /// The picker has ended and the history isn't waiting for it.
        fn ended(&mut self) -> bool {
            self.frame(None);
            !crate::colour_picker::is_open(&self.ctx) && !self.world.resource::<EditorHistory>().busy()
        }
    }

    #[test]
    fn a_colour_picked_is_one_step_and_a_cancelled_one_none() {
        use crate::colour_picker::End;
        let mut p = Picking::new();

        // Cancel: the colours tried leave nothing to undo.
        p.open();
        p.frame(Some([0.0, 1.0, 0.0]));
        p.frame(Some([0.0, 0.0, 1.0]));
        p.frame(None);
        assert_eq!(steps(&p.world), (0, 0), "nothing while it's open");
        p.end(End::Cancel);
        assert!(p.ended());
        assert_eq!(steps(&p.world), (0, 0));
        assert_eq!(objects(&mut p.world), vec![p.data.clone()]);

        // OK: one step, whatever was tried on the way.
        p.open();
        p.frame(Some([0.0, 1.0, 0.0]));
        p.frame(Some([0.2, 0.2, 0.9]));
        assert_eq!(steps(&p.world), (0, 0));
        p.end(End::Ok);
        assert!(p.ended());
        assert_eq!(steps(&p.world), (1, 0));
        undo(&mut p.world);
        assert_eq!(objects(&mut p.world), vec![p.data.clone()]);
    }

    #[test]
    fn edits_made_while_picking_are_steps_of_their_own() {
        use crate::{colour_picker::End, menu::{self, MenuCommand}};
        // Open, move, move, OK: three steps, the colour last.
        let mut p = Picking::new();
        p.open();
        p.frame(Some([0.0, 1.0, 0.0]));
        set_x(&mut p.world, p.lamp, 1.0);
        p.frame(None);
        p.frame(Some([0.0, 0.0, 1.0]));
        set_x(&mut p.world, p.lamp, 2.0);
        p.frame(None);
        assert_eq!(steps(&p.world), (2, 0), "each move a step, without the colour");
        p.end(End::Ok);
        assert!(p.ended());
        assert_eq!(steps(&p.world), (3, 0));
        undo(&mut p.world);
        assert_eq!((p.colour(), p.x()), ([1.0, 0.5, 0.2], 2.0), "the colour first");
        undo(&mut p.world);
        assert_eq!((p.colour(), p.x()), ([1.0, 0.5, 0.2], 1.0));
        undo(&mut p.world);
        assert_eq!(objects(&mut p.world), vec![p.data.clone()]);

        // Open, move, move, Ctrl+Z: the colour back, only the second move undone.
        let mut p = Picking::new();
        p.open();
        p.frame(Some([0.0, 1.0, 0.0]));
        set_x(&mut p.world, p.lamp, 1.0);
        p.frame(None);
        set_x(&mut p.world, p.lamp, 2.0);
        p.frame(None);
        assert!(p.world.resource::<EditorState>().colour_picker.changed);
        menu::run(&mut p.world, MenuCommand::Undo);
        p.frame(None);
        assert!(p.ended());
        assert_eq!((p.colour(), p.x()), ([1.0, 0.5, 0.2], 1.0));
        assert_eq!(steps(&p.world), (1, 1));
        // Cancel after moves: the moves stay, the colour leaves no step.
        p.open();
        p.frame(Some([0.0, 1.0, 0.0]));
        set_x(&mut p.world, p.lamp, 4.0);
        p.frame(None);
        p.end(End::Cancel);
        assert!(p.ended());
        assert_eq!((p.colour(), p.x(), steps(&p.world)), ([1.0, 0.5, 0.2], 4.0, (2, 0)));
    }

    #[test]
    fn leaving_the_level_keeps_the_colour_picked_and_asks_to_save_it() {
        use bevy::{
            ecs::system::RunSystemOnce,
            window::{PrimaryWindow, WindowCloseRequested},
        };
        use crate::ui::{leave_level, Leave, Leaving};
        // The window's X, and a level opened from File > Open Level or the
        // Content Browser (none of them a menu command).
        for how in ["close", "open"] {
            let mut p = Picking::new();
            p.world.insert_resource(State::new(EngineMode::Editing));
            p.world.init_resource::<NextState<EngineMode>>();
            p.world.init_resource::<Events<WindowCloseRequested>>();
            p.world.init_resource::<Events<LevelCommand>>();
            p.world.init_resource::<Events<AppExit>>();
            p.open();
            p.frame(Some([0.0, 1.0, 0.0]));
            p.frame(None);
            assert!(!p.world.resource::<EditorHistory>().unsaved(), "the pick isn't a change yet");
            match how {
                "close" => {
                    let window = p.world.spawn(PrimaryWindow).id();
                    p.world.send_event(WindowCloseRequested { window });
                }
                _ => p.world.resource_mut::<EditorState>().leaving = Some(Leaving::new(Leave::Open("Other.level.ron".into()))),
            }
            for _ in 0..5 {
                p.world.run_system_once(leave_level).unwrap();
                p.frame(None);
            }
            assert!(!crate::colour_picker::is_open(&p.ctx), "{how}: ended");
            assert_eq!(p.colour(), [0.0, 1.0, 0.0], "{how}: as OK");
            assert!(p.world.resource::<EditorHistory>().unsaved(), "{how}: Save the changes? is asked");
            assert!(p.world.resource::<EditorState>().leaving.is_some(), "{how}: still waiting for the answer");
            assert!(p.world.resource::<Events<AppExit>>().is_empty() && p.world.resource::<Events<LevelCommand>>().is_empty());
        }
    }

    #[test]
    fn while_a_colour_is_picked_the_editor_goes_on_and_ctrl_z_cancels_it_first() {
        use crate::{colour_picker::End, menu::{self, MenuCommand}};
        let mut p = Picking::new();
        set_x(&mut p.world, p.lamp, 2.0);
        p.frame(None);
        assert_eq!(steps(&p.world), (1, 0), "moved before");

        // Moved with the gizmo while picking: Cancel takes back the colour only.
        p.open();
        p.frame(Some([0.0, 1.0, 0.0]));
        set_x(&mut p.world, p.lamp, 3.0);
        p.frame(Some([0.0, 0.0, 1.0]));
        p.end(End::Cancel);
        assert!(p.ended());
        assert_eq!(p.colour(), [1.0, 0.5, 0.2], "the colour from before");
        assert_eq!(p.world.get::<Transform>(p.lamp).unwrap().translation.x, 3.0, "still moved");
        assert_eq!(steps(&p.world), (2, 0), "the move, a step of its own");
        undo(&mut p.world);
        assert_eq!(p.world.get::<Transform>(p.lamp).unwrap().translation.x, 2.0);

        // Ctrl+Z while open: the colour goes back, then the last step is undone.
        p.open();
        assert!(p.world.resource::<EditorState>().colour_picker.open);
        p.frame(Some([0.0, 1.0, 0.0]));
        let now = |world: &World| menu::MenuContext::new(false, world.resource::<EditorState>(), world.resource::<EditorHistory>(), &default());
        assert_eq!(MenuCommand::Undo.why_not(&now(&p.world)), None);
        menu::run(&mut p.world, MenuCommand::Undo);
        assert!(p.world.resource::<EditorHistory>().request.is_none(), "waits for the picker");
        p.frame(None);
        assert!(!crate::colour_picker::is_open(&p.ctx), "cancelled");
        assert_eq!(p.colour(), [1.0, 0.5, 0.2]);
        assert!(p.ended(), "and the undo ran");
        assert_eq!(p.world.get::<Transform>(p.lamp).unwrap().translation.x, 0.0, "the first move undone");
        assert_eq!(steps(&p.world), (0, 2));
        assert_eq!(p.colour(), [1.0, 0.5, 0.2]);

        // Ctrl+Z with nothing to undo: only the pick goes.
        p.open();
        p.frame(Some([0.0, 1.0, 0.0]));
        assert_eq!(MenuCommand::Undo.why_not(&now(&p.world)), None, "Undo is there for the pick");
        menu::run(&mut p.world, MenuCommand::Undo);
        p.frame(None);
        assert!(p.ended());
        assert_eq!((p.colour(), steps(&p.world)), ([1.0, 0.5, 0.2], (0, 2)));

        // Ctrl+S while open: kept as OK first, one step, and saved with it.
        p.open();
        p.frame(Some([0.0, 1.0, 0.0]));
        menu::run(&mut p.world, MenuCommand::SaveLevel);
        p.frame(None);
        assert!(p.ended());
        assert_eq!((p.colour(), steps(&p.world)), ([0.0, 1.0, 0.0], (1, 0)));
        assert!(p.world.resource::<EditorState>().show_save_as, "then saved (a new level asks for a name)");

        // Another object selected (in the viewport or the Outliner): cancelled.
        let other = spawn_object(&mut p.world, &cube());
        p.frame(None);
        p.open();
        p.frame(Some([0.0, 0.0, 1.0]));
        p.world.resource_mut::<EditorState>().selected.set([other]);
        p.frame(None);
        assert!(p.ended());
        assert_eq!(p.colour(), [0.0, 1.0, 0.0]);

        // The same object clicked again: still open.
        p.world.resource_mut::<EditorState>().selected.set([p.lamp]);
        p.open();
        p.frame(Some([0.0, 0.0, 1.0]));
        p.world.resource_mut::<EditorState>().selected.set([p.lamp]);
        p.frame(None);
        assert!(crate::colour_picker::is_open(&p.ctx));
        // A row not drawn (Details closed), Play started, another level: ended.
        for how in ["row", "play", "level"] {
            if !crate::colour_picker::is_open(&p.ctx) {
                p.open();
            }
            match how {
                "row" => {}
                "play" => {
                    let then = None;
                    let (status, ended) = crate::colour_picker::end_now(&p.ctx, then, false, Some(p.lamp), [false, true], 0);
                    p.note(status);
                    ended.unwrap().apply(&mut p.world);
                }
                _ => {
                    let (status, ended) = crate::colour_picker::end_now(&p.ctx, None, false, Some(p.lamp), [false, false], 1);
                    p.note(status);
                    assert!(ended.is_none(), "nothing put back in another level");
                }
            }
            // The row isn't drawn (`shown` stays false): ended next frame.
            p.end_frame();
            assert!(p.ended(), "{how}");
        }
    }

    #[test]
    fn actor_settings_undo_in_place() {
        let mut world = test_world();
        let e = spawn_object(&mut world, &cube());
        update_history(&mut world);
        world.entity_mut(e).insert(ActorData::new("Door"));
        update_history(&mut world);
        world.get_mut::<ActorData>(e).unwrap().set("locked", "true").unwrap();
        update_history(&mut world);
        assert_eq!(steps(&world), (2, 0));
        undo(&mut world);
        assert_eq!(world.get::<ActorData>(e), Some(&ActorData::new("Door")));
        undo(&mut world);
        assert_eq!(objects(&mut world), vec![cube()]);
    }

    /// A game's own component (`register_game_component`), as Properties changes it.
    #[derive(Component, Reflect, Default, Debug, PartialEq)]
    #[reflect(Component, Default)]
    struct Blind {
        down: bool,
        stops: Vec<u32>,
    }

    /// A game component added and changed (in the object's level data, as Properties
    /// does) is a step each, undone and redone in place.
    #[test]
    fn game_component_edits_undo_and_redo() {
        use nos_engine::game_state::GameStateAppExt;
        App::new().register_game_component::<Blind>();
        let mut world = test_world();
        let e = spawn_object(&mut world, &cube());
        update_history(&mut world);
        let mut data = object_data(world.entity(e)).unwrap();
        for down in [false, true] {
            data.game_components.insert("Blind".into(), format!("(down: {down})"));
            apply_object(&mut world, e, &data);
            update_history(&mut world);
        }
        let blind = |down: bool, stops: &[u32]| Some(Blind { down, stops: stops.to_vec() });
        assert_eq!(world.get::<Blind>(e), blind(true, &[]).as_ref());
        assert_eq!(steps(&world), (2, 0));
        undo(&mut world);
        assert_eq!(world.get::<Blind>(e), blind(false, &[]).as_ref());
        undo(&mut world);
        assert_eq!(world.get::<Blind>(e), None);
        assert_eq!(objects(&mut world), vec![cube()]);
        redo(&mut world);
        redo(&mut world);
        assert_eq!(world.get::<Blind>(e), blind(true, &[]).as_ref());

        // A list made shorter, and back with undo; redone, shorter again.
        for stops in ["[1, 2, 3]", "[1]"] {
            data.game_components.insert("Blind".into(), format!("(down: true, stops: {stops})"));
            apply_object(&mut world, e, &data);
            update_history(&mut world);
        }
        assert_eq!(world.get::<Blind>(e), blind(true, &[1]).as_ref());
        undo(&mut world);
        assert_eq!(world.get::<Blind>(e), blind(true, &[1, 2, 3]).as_ref());
        redo(&mut world);
        assert_eq!(world.get::<Blind>(e), blind(true, &[1]).as_ref());
    }

    /// A game's component naming another object.
    #[derive(Component, Reflect, Default, Debug, PartialEq)]
    #[reflect(Component, Default)]
    struct Cord {
        pulls: Option<Entity>,
    }

    /// An object a game component names, deleted and brought back by undo, is named
    /// again: the step keeps it by name, not by the entity that's gone.
    #[test]
    fn undoing_a_delete_brings_back_what_named_the_object() {
        use nos_engine::game_state::GameStateAppExt;
        App::new().register_game_component::<Cord>();
        let mut world = test_world();
        let blind = spawn_object(&mut world, &LevelObjectData::new("Blind", Transform::IDENTITY, ObjectKind::Empty));
        let mut cord = LevelObjectData::new("Cord", Transform::IDENTITY, ObjectKind::Empty);
        cord.game_components.insert("Cord".into(), "(pulls: Some(\"Blind\"))".into());
        let cord = spawn_object(&mut world, &cord);
        assert_eq!(world.get::<Cord>(cord), Some(&Cord { pulls: Some(blind) }));
        update_history(&mut world);
        despawn_object(&mut world, blind, true);
        update_history(&mut world);
        undo(&mut world);
        let mut named = world.query::<(Entity, &Name)>();
        let back = named.iter(&world).find(|(_, name)| name.as_str() == "Blind").map(|(e, _)| e).expect("back");
        assert_ne!(back, blind, "a new entity");
        assert_eq!(world.get::<Cord>(cord), Some(&Cord { pulls: Some(back) }));
    }

    #[test]
    fn a_class_array_edit_undoes_and_redoes() {
        let mut world = test_world();
        let mut notice = ActorData::new("Notice");
        notice.set("lines", r#"["Keep out."]"#).unwrap();
        let e = spawn_object(&mut world, &cube().with_actor(notice.clone()));
        update_history(&mut world);
        // As Details' Duplicate, then an empty one added with +.
        let edited = r#"["Keep out.", "Keep out.", ""]"#;
        world.get_mut::<ActorData>(e).unwrap().set("lines", edited).unwrap();
        update_history(&mut world);
        assert_eq!(steps(&world), (1, 0));
        undo(&mut world);
        assert_eq!(world.get::<ActorData>(e), Some(&notice), "the array as it was");
        redo(&mut world);
        let mut again = notice.clone();
        again.set("lines", edited).unwrap();
        assert_eq!(world.get::<ActorData>(e), Some(&again));
    }

    /// A class naming other objects (Unreal's `TObjectPtr<AActor>`).
    #[derive(Component, Default, serde::Serialize, serde::Deserialize, ClassFields)]
    #[serde(default)]
    struct Switch {
        lamp: ObjectRef,
        lamps: Vec<ObjectRef>,
    }
    impl Actor for Switch {}

    #[test]
    fn a_rename_and_what_names_the_object_are_one_undo_step() {
        let mut app = App::new();
        app.add_actor::<Switch>();
        let mut world = test_world();
        world.insert_resource(app.world_mut().remove_resource::<ActorRegistry>().unwrap());
        let named = |name: &str| LevelObjectData { name: name.into(), ..cube() };
        let lamp = spawn_object(&mut world, &named("Lamp"));
        let mut actor = ActorData::new("Switch");
        actor.set("lamp", r#""Lamp""#).unwrap();
        actor.set("lamps", r#"["Lamp", "Other", "Lamp"]"#).unwrap();
        let switch = spawn_object(&mut world, &named("Switch").with_actor(actor.clone()));
        update_history(&mut world);

        crate::references::rename_object(&mut world, lamp, "Hall Lamp");
        update_history(&mut world);
        assert_eq!(steps(&world), (1, 0), "one step");
        let mut renamed = actor.clone();
        renamed.set("lamp", r#""Hall Lamp""#).unwrap();
        renamed.set("lamps", r#"["Hall Lamp", "Other", "Hall Lamp"]"#).unwrap();
        assert_eq!(world.get::<ActorData>(switch), Some(&renamed));
        undo(&mut world);
        assert_eq!(world.get::<Name>(lamp).unwrap().as_str(), "Lamp");
        assert_eq!(world.get::<ActorData>(switch), Some(&actor), "what named it, as it was");
        redo(&mut world);
        assert_eq!(world.get::<Name>(lamp).unwrap().as_str(), "Hall Lamp");
        assert_eq!(world.get::<ActorData>(switch), Some(&renamed));

        // Renamed to another object's name: what named it stays (and shows
        // orange), rather than silently naming that other object.
        spawn_object(&mut world, &named("Desk Lamp"));
        crate::references::rename_object(&mut world, lamp, "Desk Lamp");
        assert_eq!(world.get::<ActorData>(switch), Some(&renamed));
        crate::references::rename_object(&mut world, lamp, "Hall Lamp");
        assert_eq!(world.get::<ActorData>(switch), Some(&renamed));

        // Another object still has the old name: which one was meant can't be
        // told, so what names it stays.
        spawn_object(&mut world, &named("Hall Lamp"));
        crate::references::rename_object(&mut world, lamp, "Floor Lamp");
        assert_eq!(world.get::<ActorData>(switch), Some(&renamed));
    }

    #[test]
    fn physics_setting_undoes_in_place() {
        let mut world = test_world();
        let e = spawn_object(&mut world, &cube());
        update_history(&mut world);
        world.entity_mut(e).insert(PhysicsProp { mass: 12.0, ..default() });
        update_history(&mut world);
        assert_eq!(steps(&world), (1, 0));
        undo(&mut world);
        assert_eq!(objects(&mut world), vec![cube()]);
        redo(&mut world);
        assert_eq!(world.get::<PhysicsProp>(e).unwrap().mass, 12.0);
    }

    #[test]
    fn edits_during_sequencer_playback_are_recorded() {
        let mut world = test_world();
        let data = |name: &str| LevelObjectData { name: name.into(), ..cube() };
        let animated = spawn_object(&mut world, &data("Animated"));
        let other = spawn_object(&mut world, &data("Other"));
        update_history(&mut world);
        {
            let mut active = world.resource_mut::<ActiveSequence>();
            active.sequence.key_transform("Animated", 0.0, &Transform::IDENTITY);
            active.playing = true;
        }
        for x in 1..4 {
            update_history(&mut world);
            set_x(&mut world, animated, x as f32);
        }
        assert_eq!(steps(&world), (0, 0));
        world.entity_mut(other).despawn();
        for x in 4..8 {
            update_history(&mut world);
            set_x(&mut world, animated, x as f32);
        }
        assert_eq!(steps(&world), (1, 0));
        undo(&mut world);
        assert_eq!(objects(&mut world).len(), 2);
        // Dragging the timeline holds the mouse down; that isn't an edit either.
        world.resource_mut::<EditorHistory>().busy = true;
        for x in 8..12 {
            update_history(&mut world);
            set_x(&mut world, animated, x as f32);
        }
        world.resource_mut::<ActiveSequence>().playing = false;
        world.resource_mut::<EditorHistory>().busy = false;
        update_history(&mut world);
        update_history(&mut world);
        assert_eq!(steps(&world), (0, 1));
    }

    #[test]
    fn a_pose_put_between_two_runs_is_the_sequencers() {
        let mut world = test_world();
        let e = spawn_object(&mut world, &cube());
        update_history(&mut world);
        world.resource_mut::<ActiveSequence>().sequence.key_transform("Cube", 0.0, &Transform::IDENTITY);
        // Told to put it, and put it, with no run between (`scrubbed` already taken back).
        set_x(&mut world, e, 3.0);
        world.resource_mut::<ActiveSequence>().poses += 1;
        update_history(&mut world);
        update_history(&mut world);
        assert_eq!(steps(&world), (0, 0));
        set_x(&mut world, e, 5.0);
        update_history(&mut world);
        assert_eq!(steps(&world), (1, 0), "a move of the user's still is one");
    }

    #[test]
    fn sequencer_and_level_changes_are_not_recorded() {
        let mut world = test_world();
        let e = spawn_object(&mut world, &cube());
        update_history(&mut world);
        {
            let mut active = world.resource_mut::<ActiveSequence>();
            active.sequence.key_transform("Cube", 0.0, &Transform::IDENTITY);
            active.playing = true;
        }
        for x in 1..4 {
            update_history(&mut world);
            set_x(&mut world, e, x as f32); // sequencer runs after history
        }
        world.resource_mut::<ActiveSequence>().playing = false;
        update_history(&mut world);
        update_history(&mut world);
        assert_eq!(steps(&world), (0, 0));

        set_x(&mut world, e, 9.0);
        update_history(&mut world);
        assert_eq!(steps(&world), (1, 0));
        nos_engine::level::replace_level(&mut world, &Level::empty("New"));
        update_history(&mut world);
        assert_eq!(steps(&world), (0, 0));
    }

    #[test]
    fn moved_assets_are_no_step_and_undo_finds_them() {
        let mut world = test_world();
        let kind = |path: &str| ObjectKind::Tv { video: Some(path.into()), camera: None };
        let data = LevelObjectData::new("TV", Transform::IDENTITY, kind("old.mp4"));
        // Spawned without its screen, which needs the whole engine.
        let e = world.spawn((LevelObject(data.kind), Transform::IDENTITY, Name::new("TV"))).id();
        update_history(&mut world);
        world.get_mut::<Transform>(e).unwrap().translation.x = 2.0;
        update_history(&mut world);
        let before = steps(&world);

        crate::content::follow_move(&mut world, "old.mp4", "Tapes/old.mp4");
        update_history(&mut world);
        assert_eq!(steps(&world), before);
        undo(&mut world);
        assert_eq!(world.get::<Transform>(e).unwrap().translation.x, 0.0);
        assert_eq!(world.get::<LevelObject>(e).unwrap().0, kind("Tapes/old.mp4"));
    }
}
