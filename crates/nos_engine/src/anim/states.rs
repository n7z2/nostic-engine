//! Animation states: which clips a model plays, chosen by values game code sets, as
//! Unreal's Animation Blueprint state machine and its variables.
//!
//! - **The file** ([`AnimationStates`], `Name.states.ron` in `assets/`) has the model's
//!   **values** (numbers and flags, with what they are as it starts), its **states** (each
//!   plays a clip, or a blend of clips by a value: Unreal's BlendSpace1D) and the
//!   **transitions** between them: from a state (or any), what must hold of the values, or
//!   that the state's clip is ending, and how long the two blend.
//! - **On a model** ([`set_states`]): an object's own animated model or one of its model
//!   components, like Unreal's `USkeletalMeshComponent::SetAnimInstanceClass`. It plays
//!   them in a graph of its own instead of its clip; [`clear_states`] gives it back.
//! - **Each frame** after the classes' `on_tick`: at most one transition, the first in the
//!   file's list that holds (Unreal's priority order, one a frame), then every clip of the
//!   state it's in, and of those it's still leaving, goes on. The clips of a blend play
//!   in step, each through its own length in the same time (Unreal's blend spaces), so a
//!   walk and a run put their feet down together.
//! - **Leaving a state** it fades from what it showed (a state it was still leaving
//!   too) to the new one over the transition's blend time; coming back to one it's still
//!   leaving, it fades back from where that one is, or starts it again if it says so
//!   ([`AnimState::start_again`]). None while the game is paused.
//! - **From the level** ([`ModelStates`]): a model's Properties > Animation > Animation
//!   States are played from the start of play, before its class begins (Unreal: a skeletal
//!   mesh component's Anim Class). In the editor, a file changed while playing is read
//!   again and played on from where it is.
//! - **In a tool** ([`StatesLook`], on a looked-at model): played as the file is being
//!   edited, its values set by the tool, as Unreal's Animation Blueprint editor previews.
//! - **Clip events** of the clip that weighs most in the state it's in are told, as a
//!   model's own clip's are ([`events`](super::events)).

use std::{collections::HashMap, sync::Arc, time::SystemTime};

use bevy::{animation::RepeatAnimation, prelude::*};
use serde::{Deserialize, Serialize};

use super::{AnimatedModel, AnimationLibrary};
use crate::{
    actor::{PlaySet, StopSet},
    level::components::component_entities,
    shadows::Effect,
    EngineMode,
};

/// Files of animation states end in `.states.ron`.
pub const STATES_EXTENSION: &str = "states.ron";

/// At most this many states fading out under the one it's in.
const MOST_LEAVING: usize = 4;

/// Seconds between looks at whether the files read this play changed.
const LOOK_EVERY: f32 = 1.0;

pub(super) fn build(app: &mut App) {
    app.init_resource::<StatesFiles>()
        .add_systems(
            Update,
            // Before the classes begin: their `on_begin` may set others.
            (start_from_level, read_changed_files.run_if(assets_watched)).before(PlaySet::Begin).run_if(in_state(EngineMode::Playing)),
        )
        .add_systems(OnExit(EngineMode::Playing), put_back.in_set(StopSet::Cleanup));
}

// --- The file ----------------------------------------------------------------

/// What a model plays and when: an Animation States file. Unreal: an Animation
/// Blueprint's state machine with its variables.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AnimationStates {
    /// The state it's in as it starts (Unreal: the Entry); the first if there's none of
    /// that name.
    pub start: String,
    /// The model the editor shows it on and takes clip names from; the game plays it on
    /// any model. Unreal: the Animation Blueprint's Preview Mesh.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub preview_model: String,
    /// What game code sets (Unreal: the Animation Blueprint's variables).
    pub values: Vec<AnimValue>,
    pub states: Vec<AnimState>,
    /// In the order they're tried: the first that holds is taken.
    pub transitions: Vec<AnimTransition>,
}

/// A value of the model's states, by its name, and what it is as it starts.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AnimValue {
    pub name: String,
    pub default: AnimValueKind,
}

/// A number (Unreal: a float variable) or a flag (a bool).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum AnimValueKind {
    Number(f32),
    Flag(bool),
}

impl Default for AnimValueKind {
    fn default() -> Self {
        Self::Number(0.0)
    }
}

impl AnimValueKind {
    /// As it's kept: a flag 1 when on.
    fn number(self) -> f32 {
        match self {
            Self::Number(n) => n,
            Self::Flag(on) => f32::from(u8::from(on)),
        }
    }
}

/// A state: what plays while the model is in it. Unreal: a state of the state
/// machine with a sequence player or a blend space player in it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AnimState {
    pub name: String,
    pub plays: AnimPlays,
    /// 1 as the clips were made, 2 twice as fast, less than 0 backwards. Unreal: Play Rate.
    #[serde(skip_serializing_if = "is_one")]
    pub speed: f32,
    /// Round again at the end; else it stays at the last frame. Unreal: Loop Animation.
    #[serde(skip_serializing_if = "is_on")]
    pub looping: bool,
    /// Coming back to it while it's still fading out, it starts again from its start
    /// rather than going on from where it is (what showed of it then isn't faded from: a
    /// clip plays at one place at a time). Unreal: Always Reset on Entry.
    #[serde(skip_serializing_if = "is_off")]
    pub start_again: bool,
}

impl Default for AnimState {
    fn default() -> Self {
        Self { name: String::new(), plays: AnimPlays::default(), speed: 1.0, looping: true, start_again: false }
    }
}

// What a file leaves out when it's written.
fn is_one(n: &f32) -> bool {
    *n == 1.0
}

fn is_on(on: &bool) -> bool {
    *on
}

fn is_off(on: &bool) -> bool {
    !*on
}

/// What a state plays.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum AnimPlays {
    /// One clip of the model, by name.
    Clip(String),
    /// Clips placed along a value, blended by where it is between the two either side
    /// (the nearest end's beyond them), all in step. Unreal: a BlendSpace1D.
    Blend { by: String, clips: Vec<BlendClip> },
}

impl Default for AnimPlays {
    fn default() -> Self {
        Self::Clip(String::new())
    }
}

/// A clip of a blend, at a value.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BlendClip {
    pub clip: String,
    pub at: f32,
}

/// A way from one state to another. Unreal: a transition with its rule and Duration.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AnimTransition {
    /// The state it's from; "" for any but `to`.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub from: String,
    pub to: String,
    /// Tests of the values that must all hold.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub when: Vec<AnimCondition>,
    /// Also only once the state's clip has no more than `blend` seconds to go (each
    /// time round, if it loops). Unreal: Automatic Rule Based on Sequence Player in State.
    #[serde(skip_serializing_if = "is_off")]
    pub at_end: bool,
    /// Seconds the two blend. Unreal: the transition's Duration.
    pub blend: f32,
}

impl Default for AnimTransition {
    fn default() -> Self {
        Self { from: String::new(), to: String::new(), when: Vec::new(), at_end: false, blend: 0.2 }
    }
}

/// A test of one value.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AnimCondition {
    pub value: String,
    pub test: AnimTest,
}

/// How a value is tested; a flag counts as 1 when on, 0 when off.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum AnimTest {
    Above(f32),
    Below(f32),
    AtLeast(f32),
    AtMost(f32),
    Is(f32),
    IsNot(f32),
    /// A flag that's on (a number that isn't 0).
    On,
    Off,
}

impl Default for AnimTest {
    fn default() -> Self {
        Self::On
    }
}

impl AnimTest {
    fn holds(self, value: f32) -> bool {
        match self {
            Self::Above(than) => value > than,
            Self::Below(than) => value < than,
            Self::AtLeast(than) => value >= than,
            Self::AtMost(than) => value <= than,
            Self::Is(than) => value == than,
            Self::IsNot(than) => value != than,
            Self::On => value != 0.0,
            Self::Off => value == 0.0,
        }
    }
}

impl AnimationStates {
    /// Read from its text.
    pub fn from_text(text: &str) -> Result<Self, String> {
        ron::from_str(text).map_err(|e| e.to_string())
    }

    /// As its file says it: each value, state and transition on a line of its own,
    /// what's as usual left out. [`from_text`](Self::from_text) reads it back the same.
    pub fn to_text(&self) -> String {
        let config = ron::ser::PrettyConfig::new().struct_names(false).depth_limit(2).indentor("    ".to_owned()).new_line("\n".to_owned());
        let mut text = ron::ser::to_string_pretty(self, config).unwrap_or_default();
        text.push('\n');
        text
    }

    fn state(&self, name: &str) -> Option<usize> {
        self.states.iter().position(|state| state.name == name)
    }

    fn value(&self, name: &str) -> Option<usize> {
        self.values.iter().position(|value| value.name == name)
    }

    /// The state it starts in.
    fn start(&self) -> usize {
        self.state(&self.start).unwrap_or(0)
    }

    /// What doesn't fit together: names of states and values that aren't there,
    /// two of one name. Each is said in the log as the file is read; what it names is
    /// left out.
    pub fn problems(&self) -> Vec<String> {
        let mut problems = Vec::new();
        if self.states.is_empty() {
            problems.push("it has no states".to_owned());
        } else if !self.start.is_empty() && self.state(&self.start).is_none() {
            problems.push(format!("it starts in {:?}, which isn't one of its states: it starts in the first", self.start));
        }
        for (nth, state) in self.states.iter().enumerate() {
            if self.state(&state.name) != Some(nth) {
                problems.push(format!("two states are called {:?}", state.name));
            }
            if let AnimPlays::Blend { by, .. } = &state.plays {
                if self.value(by).is_none() {
                    problems.push(format!("state {:?} blends by {by:?}, which isn't one of its values", state.name));
                }
            }
        }
        for (nth, value) in self.values.iter().enumerate() {
            if self.value(&value.name) != Some(nth) {
                problems.push(format!("two values are called {:?}", value.name));
            }
        }
        for way in &self.transitions {
            for (end, name) in [("from", &way.from), ("to", &way.to)] {
                if self.state(name).is_none() && !(end == "from" && name.is_empty()) {
                    problems.push(format!("a transition is {end} {name:?}, which isn't one of its states"));
                }
            }
            for test in &way.when {
                if self.value(&test.value).is_none() {
                    problems.push(format!("a transition to {:?} tests {:?}, which isn't one of its values", way.to, test.value));
                }
            }
        }
        problems
    }
}

/// The files read this play, by the path they were asked for by, with when each was
/// last changed: read once, and in the editor again when changed ([`read_changed_files`]).
#[derive(Resource, Default)]
struct StatesFiles {
    read: HashMap<String, (Arc<AnimationStates>, Option<SystemTime>)>,
    /// When it last looked for changes, in real seconds.
    looked: f32,
}

fn changed_at(file: &str) -> Option<SystemTime> {
    std::fs::metadata(crate::asset_root().join(file)).and_then(|facts| facts.modified()).ok()
}

/// `file` (in `assets/`) read, its problems said in the log; refused if it has no states.
fn read_file(file: &str) -> Result<AnimationStates, String> {
    let path = crate::asset_root().join(file);
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let states = AnimationStates::from_text(&text).map_err(|e| format!("{file}: {e}"))?;
    for problem in states.problems() {
        warn!("Animation states {file}: {problem}");
    }
    if states.states.is_empty() {
        return Err(format!("{file} has no states"));
    }
    Ok(states)
}

fn read(world: &mut World, file: &str) -> Result<Arc<AnimationStates>, String> {
    if let Some((read, _)) = world.resource::<StatesFiles>().read.get(file) {
        return Ok(read.clone());
    }
    let stamp = changed_at(file);
    let states = Arc::new(read_file(file)?);
    world.resource_mut::<StatesFiles>().read.insert(file.to_owned(), (states.clone(), stamp));
    Ok(states)
}

/// The game's files are watched for changes: in the editor, not in a game.
fn assets_watched(server: Option<Res<AssetServer>>) -> bool {
    server.is_some_and(|server| server.watching_for_changes())
}

/// In the editor ([`assets_watched`]), a file read this play that's changed (saved in its
/// Animation States tab, or another program) is read again, and each model playing it goes on with it from where
/// it is ([`StatesPlay::take_over`]): Unreal's Animation Blueprint compiled while playing
/// in the editor. One that can't be read now, or has no states, is said once; they play
/// on as they were.
fn read_changed_files(time: Res<Time<Real>>, mut files: ResMut<StatesFiles>, mut plays: Query<&mut StatesPlay>) {
    let now = time.elapsed_secs();
    if now - files.looked < LOOK_EVERY {
        return;
    }
    files.looked = now;
    let changed: Vec<(String, Option<SystemTime>)> =
        files.read.iter().map(|(file, (_, stamp))| (file.clone(), *stamp, changed_at(file))).filter(|(_, was, is)| was != is).map(|(file, _, is)| (file, is)).collect();
    for (file, stamp) in changed {
        let Some((states, was)) = files.read.get_mut(&file) else { continue };
        *was = stamp;
        match read_file(&file) {
            Ok(read) if read == **states => {}
            Ok(read) => {
                *states = Arc::new(read);
                for mut play in plays.iter_mut().filter(|play| play.file == file) {
                    play.take_over(states.clone());
                }
            }
            Err(why) => warn!("Animation states, read again: {why}; they play on as they were"),
        }
    }
}

// --- From the level -------------------------------------------------------------

/// The Animation States file an animated model of the level plays from the start of
/// play: its Properties > Animation > Animation States
/// ([`crate::level::LevelObjectData::animation_states`]). Unreal: a skeletal mesh
/// component's Anim Class.
#[derive(Component, Clone, Debug, PartialEq)]
pub struct ModelStates(pub String);

/// The animated model was there this play, its [`ModelStates`] (if any) put on.
#[derive(Component)]
struct StatesStarted;

/// Each animated model of the level with Animation States plays them, as play starts or
/// as it's made while playing, before the classes begin (their `on_begin` may change
/// them). Given, changed or taken off while playing (in Properties), they count from the
/// next Play.
fn start_from_level(mut commands: Commands, models: Query<(Entity, Option<&ModelStates>), (Without<StatesStarted>, With<AnimatedModel>)>) {
    for (model, wanted) in &models {
        commands.entity(model).insert(StatesStarted);
        let Some(file) = wanted.map(|wanted| wanted.0.clone()) else { continue };
        commands.queue(move |world: &mut World| {
            if world.get::<StatesPlay>(model).is_some() {
                return;
            }
            match read(world, &file) {
                Ok(states) => put_on(world, model, &file, states),
                Err(why) => warn!("Animation states: {why}"),
            }
        });
    }
}

// --- On a model --------------------------------------------------------------

/// A state the model is in, or still leaving.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Layer {
    state: usize,
    /// How far through its clips, 0 to 1 (each clip of a blend as far through its own).
    phase: f32,
    /// Seconds since it came in.
    time: f32,
}

impl Layer {
    /// A state come into anew: at its clips' start, or their end if it plays backwards.
    fn entering(states: &AnimationStates, state: usize) -> Self {
        let backwards = states.states[state].speed < 0.0;
        Self { state, phase: if backwards { 1.0 } else { 0.0 }, time: 0.0 }
    }
}

/// The graph the states play in, made from the model's clips.
#[derive(Clone, Debug)]
struct Built {
    graph: Handle<AnimationGraph>,
    /// The graph of the model's own clips it was made from: made again when the model is.
    from: AssetId<AnimationGraph>,
    player: Entity,
    /// For each state, its clips' nodes, in the order they're in the file; none for a clip
    /// the model hasn't got.
    nodes: Vec<Vec<Option<(AnimationNodeIndex, Handle<AnimationClip>)>>>,
}

/// On a model that plays animation states.
#[derive(Component, Clone, Debug)]
pub struct StatesPlay {
    file: String,
    states: Arc<AnimationStates>,
    /// Of each of the file's values.
    values: Vec<f32>,
    current: Layer,
    /// The states it's leaving, each with its share of what's under the one it's in.
    leaving: Vec<(Layer, f32)>,
    /// How far the one it's in has come in, 0 to 1, over `blend` seconds.
    fade: f32,
    blend: f32,
    built: Option<Built>,
    /// The clip that weighs most in the state it's in, whose events are told.
    pub(crate) leading: Option<(String, AnimationNodeIndex)>,
    /// Values asked for that the file hasn't got, said once each.
    unknown: Vec<String>,
}

impl StatesPlay {
    fn new(file: &str, states: Arc<AnimationStates>) -> Self {
        let values = states.values.iter().map(|value| value.default.number()).collect();
        let current = Layer::entering(&states, states.start());
        Self { file: file.to_owned(), states, values, current, leaving: Vec::new(), fade: 1.0, blend: 0.0, built: None, leading: None, unknown: Vec::new() }
    }

    /// The name of the state it's in.
    pub fn state(&self) -> &str {
        &self.states.states[self.current.state].name
    }

    fn value(&mut self, name: &str) -> Option<&mut f32> {
        let Some(nth) = self.states.value(name) else {
            if !self.unknown.iter().any(|known| known == name) {
                warn!("Animation states {}: no value {name:?}", self.file);
                self.unknown.push(name.to_owned());
            }
            return None;
        };
        Some(&mut self.values[nth])
    }

    /// `states` (the file as it is now) in place of those it plays, on from where it is:
    /// its values and the states it shows kept by their names, those that are gone as the
    /// new ones start. One with no states isn't taken over: it plays on as it was.
    pub(crate) fn take_over(&mut self, states: Arc<AnimationStates>) {
        if states.states.is_empty() {
            return;
        }
        let old = std::mem::replace(&mut self.states, states.clone());
        let kept = |nth: Option<usize>, values: &[f32]| nth.and_then(|nth| values.get(nth).copied());
        self.values = states.values.iter().map(|value| kept(old.value(&value.name), &self.values).unwrap_or(value.default.number())).collect();
        let again = |layer: Layer| states.state(&old.states.get(layer.state)?.name).map(|state| Layer { state, ..layer });
        let current = again(self.current);
        self.current = current.unwrap_or_else(|| Layer::entering(&states, states.start()));
        let leaving: Vec<(Layer, f32)> = match current {
            Some(current) => self.leaving.iter().filter_map(|(layer, share)| Some((again(*layer)?, *share))).filter(|(layer, _)| layer.state != current.state).collect(),
            None => Vec::new(),
        };
        let total: f32 = leaving.iter().map(|(_, share)| share).sum();
        self.leaving = leaving.into_iter().map(|(layer, share)| (layer, share / total.max(f32::EPSILON))).collect();
        if self.leaving.is_empty() {
            self.fade = 1.0;
        }
        (self.built, self.leading) = (None, None);
        self.unknown.clear();
    }

    /// Goes to state `to` over `blend` seconds.
    fn go_to(&mut self, to: usize, blend: f32) {
        // What shows now, each by its weight.
        let mut shown: Vec<(Layer, f32)> = vec![(self.current, self.fade)];
        shown.extend(self.leaving.iter().map(|(layer, share)| (*layer, share * (1.0 - self.fade))));
        // Back to one it's still leaving: from where that one is, or from its start (a
        // clip can't play at two places: what showed of it goes).
        let (mut current, mut fade) = (Layer::entering(&self.states, to), 0.0);
        if let Some(nth) = shown.iter().position(|(layer, _)| layer.state == to) {
            let (layer, weight) = shown.remove(nth);
            if !self.states.states[to].start_again {
                (current, fade) = (Layer { time: 0.0, ..layer }, weight);
            }
        }
        shown.retain(|(_, weight)| *weight > 0.001);
        shown.sort_by(|a, b| b.1.total_cmp(&a.1));
        shown.truncate(MOST_LEAVING);
        let total: f32 = shown.iter().map(|(_, weight)| weight).sum();
        self.leaving = shown.into_iter().map(|(layer, weight)| (layer, weight / total.max(f32::EPSILON))).collect();
        self.current = current;
        self.blend = blend.max(0.0);
        self.fade = if self.blend > 0.0 && !self.leaving.is_empty() { fade } else { 1.0 };
        if self.fade >= 1.0 {
            self.leaving.clear();
        }
    }

    /// The first transition that holds now, if any, with `dt` seconds of this frame to
    /// play. `lengths` are the clips' lengths.
    fn transition(&self, lengths: &dyn Fn(usize, usize) -> f32, dt: f32) -> Option<(usize, f32)> {
        let states = &self.states;
        let now = self.current.state;
        states.transitions.iter().find_map(|way| {
            let to = states.state(&way.to)?;
            let from = if way.from.is_empty() { None } else { Some(states.state(&way.from)?) };
            if to == now || from.is_some_and(|from| from != now) {
                return None;
            }
            let holds = way.when.iter().all(|test| states.value(&test.value).is_some_and(|nth| test.test.holds(self.values[nth])));
            // (An end within this frame counts: a looping one goes round before it's 0.)
            let ending = !way.at_end || self.seconds_to_go(self.current, lengths) <= way.blend.max(dt);
            (holds && ending).then_some((to, way.blend))
        })
    }

    /// How much each clip of a state weighs (summing to 1), by the values now.
    fn weights(&self, state: usize) -> Vec<f32> {
        let state = &self.states.states[state];
        let AnimPlays::Blend { by, clips } = &state.plays else { return vec![1.0] };
        let mut weights = vec![0.0; clips.len()];
        let Some(by) = self.states.value(by).map(|nth| self.values[nth]) else {
            if let Some(first) = weights.first_mut() {
                *first = 1.0;
            }
            return weights;
        };
        let mut order: Vec<usize> = (0..clips.len()).collect();
        order.sort_by(|a, b| clips[*a].at.total_cmp(&clips[*b].at));
        let (Some(&first), Some(&last)) = (order.first(), order.last()) else { return weights };
        if by <= clips[first].at || by.is_nan() {
            weights[first] = 1.0;
        } else if by >= clips[last].at {
            weights[last] = 1.0;
        } else {
            for pair in order.windows(2) {
                let (low, high) = (clips[pair[0]].at, clips[pair[1]].at);
                if by >= low && by < high {
                    let t = (by - low) / (high - low);
                    weights[pair[0]] = 1.0 - t;
                    weights[pair[1]] = t;
                    break;
                }
            }
        }
        weights
    }

    /// Seconds one time through a state's clips takes, blended by their weights.
    fn cycle(&self, state: usize, lengths: &dyn Fn(usize, usize) -> f32) -> f32 {
        self.weights(state).iter().enumerate().map(|(nth, weight)| weight * lengths(state, nth)).sum()
    }

    fn seconds_to_go(&self, layer: Layer, lengths: &dyn Fn(usize, usize) -> f32) -> f32 {
        let state = &self.states.states[layer.state];
        let cycle = self.cycle(layer.state, lengths);
        if cycle <= 0.0 {
            return 0.0;
        }
        if state.speed == 0.0 {
            return f32::INFINITY;
        }
        let left = if state.speed > 0.0 { 1.0 - layer.phase } else { layer.phase };
        left * cycle / state.speed.abs()
    }

    /// One frame on: a transition, then each layer's clips set for Bevy to play `dt`
    /// seconds of.
    fn step(&mut self, dt: f32, player: &mut AnimationPlayer, clips: &Assets<AnimationClip>) {
        let Some(built) = self.built.take() else { return };
        let length = |state: usize, nth: usize| -> f32 {
            built.nodes.get(state).and_then(|nodes| nodes.get(nth)).and_then(|node| node.as_ref()).and_then(|(_, clip)| clips.get(clip)).map_or(0.0, |clip| clip.duration())
        };
        if dt > 0.0 {
            if let Some((to, blend)) = self.transition(&length, dt) {
                self.go_to(to, blend);
            }
            self.fade = if self.blend > 0.0 { (self.fade + dt / self.blend).min(1.0) } else { 1.0 };
            if self.fade >= 1.0 {
                self.leaving.clear();
            }
        }

        let mut layers: Vec<(Layer, f32)> = vec![(self.current, self.fade)];
        layers.extend(self.leaving.iter().map(|(layer, share)| (*layer, share * (1.0 - self.fade))));
        let mut used: Vec<AnimationNodeIndex> = Vec::new();
        self.leading = None;
        for (nth_layer, (layer, weight)) in layers.iter().enumerate() {
            let state = &self.states.states[layer.state];
            let weights = self.weights(layer.state);
            let cycle = self.cycle(layer.state, &length);
            let mut heaviest = -1.0;
            for (nth, clip_weight) in weights.iter().enumerate() {
                let Some(Some((node, _))) = built.nodes[layer.state].get(nth) else { continue };
                let length = length(layer.state, nth);
                let active = player.play(*node);
                active.set_repeat(if state.looping { RepeatAnimation::Forever } else { RepeatAnimation::Never });
                active.seek_to(layer.phase * length);
                // Through its own length in the time the blend takes for one.
                active.set_speed(if cycle > 0.0 { state.speed * length / cycle } else { 0.0 });
                active.set_weight(weight * clip_weight);
                used.push(*node);
                if nth_layer == 0 && *clip_weight > heaviest {
                    heaviest = *clip_weight;
                    let name = match &state.plays {
                        AnimPlays::Clip(clip) => clip.clone(),
                        AnimPlays::Blend { clips, .. } => clips[nth].clip.clone(),
                    };
                    self.leading = Some((name, *node));
                }
            }
        }
        let unused: Vec<AnimationNodeIndex> = player.playing_animations().map(|(node, _)| *node).filter(|node| !used.contains(node)).collect();
        for node in unused {
            player.stop(node);
        }

        // As Bevy will have them after this frame.
        let advance = |me: &Self, layer: &mut Layer| {
            let state = &me.states.states[layer.state];
            let cycle = me.cycle(layer.state, &length);
            if cycle > 0.0 {
                layer.phase += dt * state.speed / cycle;
            }
            layer.phase = if state.looping { layer.phase.rem_euclid(1.0) } else { layer.phase.clamp(0.0, 1.0) };
            layer.time += dt;
        };
        let mut current = self.current;
        advance(self, &mut current);
        self.current = current;
        let mut leaving = std::mem::take(&mut self.leaving);
        for (layer, _) in &mut leaving {
            advance(self, layer);
        }
        self.leaving = leaving;
        self.built = Some(built);
    }
}

/// The model of `object` that animation states go on: its own, else its first model
/// component. Not a widget's or a tool's.
pub(crate) fn model_of(world: &World, object: Entity) -> Option<Entity> {
    let is_model = |e: Entity| world.get::<AnimatedModel>(e).is_some() && world.get::<Effect>(e).is_none();
    if is_model(object) {
        return Some(object);
    }
    component_entities(world, object).into_iter().find(|e| is_model(*e))
}

/// The model of `object` that plays animation states: itself, else its first component
/// that does.
fn playing(world: &World, object: Entity) -> Option<Entity> {
    if world.get::<StatesPlay>(object).is_some() {
        return Some(object);
    }
    component_entities(world, object).into_iter().find(|e| world.get::<StatesPlay>(*e).is_some())
}

/// Plays the animation states of `file` (in `assets/`) on the model of `object` (its own,
/// or its first model component) in place of its clip, from their start, until play
/// stops; "" takes them off. False (and said in the log) if it has no animated model,
/// or the file can't be read or has no states.
pub fn set_states(world: &mut World, object: Entity, file: &str) -> bool {
    let Some(model) = model_of(world, object) else {
        warn!("Animation states {file:?}: {object} has no animated model to play them on");
        return false;
    };
    if file.is_empty() {
        clear_states(world, model);
        return true;
    }
    match read(world, file) {
        Ok(states) => {
            put_on(world, model, file, states);
            true
        }
        Err(why) => {
            warn!("Animation states: {why}");
            false
        }
    }
}

/// Plays `states` on `model` (an animated model), as if read from `file`.
pub(crate) fn put_on(world: &mut World, model: Entity, file: &str, states: Arc<AnimationStates>) {
    clear_states(world, model);
    world.entity_mut(model).insert(StatesPlay::new(file, states));
}

/// Takes animation states off `model`: it plays its own clip again from its start.
pub fn clear_states(world: &mut World, model: Entity) {
    if world.entity_mut(model).take::<StatesPlay>().is_none() {
        return;
    }
    let Some(library) = world.get::<AnimationLibrary>(model).cloned() else { return };
    let Some(model_data) = world.get::<AnimatedModel>(model).cloned() else { return };
    let Some(player) = library.player else { return };
    let Ok(mut entity) = world.get_entity_mut(player) else { return };
    entity.insert(AnimationGraphHandle(library.graph.clone()));
    let mut transitions = AnimationTransitions::new();
    if let Some(mut animations) = entity.get_mut::<AnimationPlayer>() {
        animations.stop_all();
        if let Some(clip) = library.starts_with(&model_data) {
            transitions.play(&mut animations, clip.node, std::time::Duration::ZERO).repeat();
        }
    }
    entity.insert(transitions);
}

/// The file of the animation states `object`'s model plays; "" for none.
pub fn states_of(world: &World, object: Entity) -> String {
    playing(world, object).and_then(|model| world.get::<StatesPlay>(model)).map_or(String::new(), |play| play.file.clone())
}

/// The state it's in; "" if it plays none.
pub fn state_of(world: &World, object: Entity) -> String {
    playing(world, object).and_then(|model| world.get::<StatesPlay>(model)).map_or(String::new(), |play| play.state().to_owned())
}

/// Seconds since it came into the state it's in; 0 if it plays none.
pub fn time_in_state(world: &World, object: Entity) -> f32 {
    playing(world, object).and_then(|model| world.get::<StatesPlay>(model)).map_or(0.0, |play| play.current.time)
}

/// Sets one of its values (a flag is on for any number but 0); nothing (said once) if
/// it has none of that name, nothing if it plays no states.
pub fn set_value(world: &mut World, object: Entity, name: &str, value: f32) {
    let Some(model) = playing(world, object) else { return };
    if !value.is_finite() {
        return;
    }
    if let Some(at) = world.get_mut::<StatesPlay>(model).unwrap().value(name) {
        *at = value;
    }
}

/// One of its values (a flag 1 when on); 0 if it has none of that name.
pub fn value_of(world: &mut World, object: Entity, name: &str) -> f32 {
    let Some(model) = playing(world, object) else { return 0.0 };
    world.get_mut::<StatesPlay>(model).unwrap().value(name).map_or(0.0, |at| *at)
}

/// Builds each model's graph for its states when its clips are there, and plays a frame
/// of them: after the classes' `on_tick`, before Bevy plays the clips on.
pub(super) fn play_states(
    time: Res<Time>,
    clips: Res<Assets<AnimationClip>>,
    mut graphs: ResMut<Assets<AnimationGraph>>,
    mut models: Query<(&mut StatesPlay, &AnimationLibrary)>,
    mut players: Query<(&mut AnimationPlayer, &mut AnimationGraphHandle, Option<&mut AnimationTransitions>)>,
) {
    for (mut play, library) in &mut models {
        let Some(player) = library.player else { continue };
        let Ok((mut animations, mut graph, transitions)) = players.get_mut(player) else { continue };
        let up_to_date = play.built.as_ref().is_some_and(|built| built.player == player && built.from == library.graph.id() && built.graph == graph.0);
        if !up_to_date {
            let built = build_graph(&play, library, player, &mut graphs);
            graph.0 = built.graph.clone();
            animations.stop_all();
            // (Bevy's fades would weigh the clip of the model's own graph's node.)
            if let Some(mut transitions) = transitions {
                *transitions = AnimationTransitions::new();
            }
            play.built = Some(built);
        }
        play.step(time.delta_secs(), &mut animations, &clips);
    }
}

fn build_graph(play: &StatesPlay, library: &AnimationLibrary, player: Entity, graphs: &mut Assets<AnimationGraph>) -> Built {
    let mut graph = AnimationGraph::new();
    let mut missing = Vec::new();
    let mut node = |clip: &str, graph: &mut AnimationGraph| match library.clips.get(clip) {
        Some(entry) => Some((graph.add_clip(entry.clip.clone(), 1.0, graph.root), entry.clip.clone())),
        None => {
            missing.push(clip.to_owned());
            None
        }
    };
    let nodes = play
        .states
        .states
        .iter()
        .map(|state| match &state.plays {
            AnimPlays::Clip(clip) => vec![node(clip, &mut graph)],
            AnimPlays::Blend { clips, .. } => clips.iter().map(|sample| node(&sample.clip, &mut graph)).collect(),
        })
        .collect();
    missing.sort();
    missing.dedup();
    // (A tool's, which says so itself, has no file.)
    for clip in missing.into_iter().filter(|_| !play.file.is_empty()) {
        warn!("Animation states {}: the model has no clip {clip:?} (it has {:?})", play.file, library.clip_names());
    }
    Built { graph: graphs.add(graph), from: library.graph.id(), player, nodes }
}

// --- In a tool ----------------------------------------------------------------

/// Animation states a tool plays on a model it looks at
/// ([`ModelLook::states`](crate::widget::look::ModelLook::states)), as Unreal's Animation
/// Blueprint editor previews one: the file as it's being edited, its values as the tool
/// sets them (Unreal's Anim Preview Editor). It tells no events, and goes on by real time
/// while it's seen.
#[derive(Clone, Debug, PartialEq)]
pub struct StatesLook {
    pub states: Arc<AnimationStates>,
    /// Values set by their names in place of their defaults; a flag is on for any number
    /// but 0.
    pub values: Vec<(String, f32)>,
    /// Going on; else it stays where it is, a blend still following its value.
    pub playing: bool,
    /// Another number than before starts it again in its start state.
    pub start_over: u32,
    /// Where it is, as the look plays it: the state it's in and seconds in it.
    pub state: String,
    pub time: f32,
}

impl StatesLook {
    /// `states` played from their start, with their values as they start.
    pub fn new(states: Arc<AnimationStates>) -> Self {
        Self { states, values: Vec::new(), playing: true, start_over: 0, state: String::new(), time: 0.0 }
    }
}

/// A looked-at model's states as it plays them.
#[derive(Default)]
pub(crate) struct LookPlay {
    play: Option<StatesPlay>,
    start_over: u32,
}

impl LookPlay {
    pub(crate) fn is_playing(&self) -> bool {
        self.play.is_some()
    }
}

/// A frame of `wanted` on a looked-at model: with `library`'s clips on `player` (an
/// entity with its animation player and graph), `dt` seconds on if it plays. The state
/// it's in is written into `wanted`. Gives false if what it shows is as it was. A file
/// with no states plays nothing: the model is left to be put at rest, in no state.
pub(crate) fn play_look(
    look: &mut LookPlay,
    wanted: &mut StatesLook,
    library: &AnimationLibrary,
    (player, animations, graph): (Entity, &mut AnimationPlayer, &mut AnimationGraphHandle),
    graphs: &mut Assets<AnimationGraph>,
    clips: &Assets<AnimationClip>,
    dt: f32,
) -> bool {
    if wanted.states.states.is_empty() {
        (wanted.state, wanted.time) = (String::new(), 0.0);
        let stopped = look.play.take().is_some();
        if stopped {
            animations.stop_all();
        }
        return stopped;
    }
    let mut changed = false;
    match &mut look.play {
        Some(play) if look.start_over == wanted.start_over => {
            // (Each change to it is a new one, as it's edited.)
            if *play.states != *wanted.states {
                play.take_over(wanted.states.clone());
                changed = true;
            }
        }
        _ => {
            look.play = Some(StatesPlay::new("", wanted.states.clone()));
            look.start_over = wanted.start_over;
            changed = true;
        }
    }
    let Some(play) = look.play.as_mut() else { return false };
    for (name, value) in &wanted.values {
        let Some(nth) = play.states.value(name).filter(|_| value.is_finite()) else { continue };
        if play.values[nth] != *value {
            play.values[nth] = *value;
            changed = true;
        }
    }
    let up_to_date = play.built.as_ref().is_some_and(|built| built.player == player && built.from == library.graph.id() && built.graph == graph.0);
    if !up_to_date {
        let built = build_graph(play, library, player, graphs);
        graph.0 = built.graph.clone();
        animations.stop_all();
        play.built = Some(built);
        changed = true;
    }
    let dt = if wanted.playing { dt.max(0.0) } else { 0.0 };
    if !changed && dt == 0.0 {
        return false;
    }
    play.step(dt, animations, clips);
    // Where the clips are now is what's shown: the look keeps its own time.
    for (_, active) in animations.playing_animations_mut() {
        active.pause();
    }
    (wanted.state, wanted.time) = (play.state().to_owned(), play.current.time);
    true
}

/// Play stops: every model plays its own clip again.
fn put_back(world: &mut World) {
    let models: Vec<Entity> = world.query_filtered::<Entity, With<StatesPlay>>().iter(world).collect();
    for model in models {
        clear_states(world, model);
    }
    let started: Vec<Entity> = world.query_filtered::<Entity, With<StatesStarted>>().iter(world).collect();
    for model in started {
        world.entity_mut(model).remove::<StatesStarted>();
    }
    world.resource_mut::<StatesFiles>().read.clear();
}

#[cfg(test)]
#[path = "states_tests.rs"]
mod tests;
