//! Particle systems: several emitters kept together in a file of `assets/`
//! (`.particles.ron`), played where a Particles object or component names it
//! (Properties > Particles > Particle System) or where game code spawns it
//! (`particles.spawn_at`). Like Unreal's Niagara System asset (`UNiagaraSystem`) with
//! its emitters, and Unity's particle system with its sub-systems.
//!
//! Each emitter has the settings a Particles object has ([`Particles`]), with what
//! they do over a particle's life ([`LifeKey`], [`ColorKey`]) and when it gives them
//! off (a burst, a duration, a delay, repeating). Files are read once and, in the
//! editor, again when they change ([`read_changed_files`]).

use std::{borrow::Cow, collections::HashMap, sync::Arc, time::SystemTime};

use bevy::prelude::*;
use serde::{Deserialize, Serialize};

use super::{
    gpu::{MOST_KEYS_ON_GRAPHICS_CARD, MOST_ON_GRAPHICS_CARD},
    Particles, SimulateOn,
};

/// The ending of a particle system's file.
pub const PARTICLE_SYSTEM_EXTENSION: &str = "particles.ron";

/// How often, in real seconds, the editor looks whether a file read has changed.
const LOOK_EVERY: f32 = 0.5;

/// Emitters played together, kept as a file (`.particles.ron`). Unreal: a Niagara
/// System (`UNiagaraSystem`); Unity: a Particle System with sub-emitters.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ParticleSystem {
    /// In the order they're drawn over each other, the last on top.
    pub emitters: Vec<Emitter>,
    /// Named numbers and colours, with their defaults, that game code
    /// (`particles.set_number`) and the level set on what plays it, and its emitters'
    /// settings use ([`Emitter::bindings`]). Unreal: a Niagara System's User Parameters.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub parameters: Vec<UserParameter>,
}

/// A value of a particle system set on what plays it (by game code, or the level), its
/// emitters' settings scaled by it ([`ParameterBinding`]). In the file, its default.
/// Unreal: a Niagara System's User Parameter (`User.SparkAmount`), set with
/// `UNiagaraComponent::SetVariableFloat`; Unity: a VFX Graph's exposed property, set with
/// `VisualEffect.SetFloat` / `SetVector4`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UserParameter {
    /// What it's called ("Amount", "Spark Colour").
    pub name: String,
    pub value: ParameterValue,
}

/// A [`UserParameter`]'s value: a number or a colour.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum ParameterValue {
    Number(f32),
    /// sRGB with alpha, 0 to 1.
    Colour([f32; 4]),
}

impl ParameterValue {
    /// Whether `other` is of the same kind (both numbers, or both colours).
    pub fn same_kind(&self, other: &ParameterValue) -> bool {
        std::mem::discriminant(self) == std::mem::discriminant(other)
    }
}

/// An emitter's setting a [`ParameterBinding`] scales.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum EmitterSetting {
    /// New ones per second.
    #[default]
    Rate,
    /// How many its burst gives off (rounded).
    Burst,
    /// How long each lives.
    Life,
    /// How big they are, over their life too.
    Size,
    /// How fast they're given off, their spread too.
    Speed,
    /// Their colour, over their life too: times a colour parameter, R, G, B and A each.
    Colour,
}

impl EmitterSetting {
    /// Scaled by a colour parameter; the others by a number.
    pub fn takes_colour(self) -> bool {
        self == EmitterSetting::Colour
    }
}

/// One of an emitter's settings times a [`UserParameter`] of its system, as what plays it
/// has it: Rate, Burst, Life, Size or Speed times a number (2 gives twice as many, 0
/// none), Colour times a colour (white leaves it as it is). Unreal: a module's input
/// linked to a User parameter (a Spawn Rate times `User.Amount`); Unity: a module's
/// multiplier (`emission.rateOverTimeMultiplier`, `main.startSizeMultiplier`), or a VFX
/// Graph block's input linked to an exposed property.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ParameterBinding {
    pub setting: EmitterSetting,
    /// The name of the system's parameter.
    pub parameter: String,
}

/// One emitter of a [`ParticleSystem`]. Unreal: an emitter of a Niagara System.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Emitter {
    /// What it's called in the system ("Sparks", "Smoke").
    pub name: String,
    /// Plays; off, it's kept but gives off nothing. Unreal: an emitter's enabled box.
    pub on: bool,
    /// Its settings, as a Particles object's (its `system` isn't used).
    pub particles: Particles,
    /// Other emitters of the system that give off particles where each of its own is
    /// born, dies or hits the level (a spark's smoke where it burns out), or other
    /// particle systems played there. Unreal: an emitter's Generate Death / Location /
    /// Collision Event and the Event Handler of the emitter it spawns in; Unity: the Sub
    /// Emitters module.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub starts: Vec<EmitterStart>,
    /// Its settings scaled by the system's user parameters ([`ParticleSystem::parameters`]).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub bindings: Vec<ParameterBinding>,
}

impl Default for Emitter {
    fn default() -> Self {
        Self { name: "Emitter".into(), on: true, particles: Particles::default(), starts: Vec::new(), bindings: Vec::new() }
    }
}

impl Emitter {
    /// What it does that isn't done where it's worked out on the graphics card
    /// ([`SimulateOn::GraphicsCard`]), in words; nothing on the processor.
    pub fn left_out_on_graphics_card(&self) -> Vec<String> {
        let (p, name) = (&self.particles, &self.name);
        if p.simulate_on != SimulateOn::GraphicsCard {
            return Vec::new();
        }
        let mut left_out = Vec::new();
        let there = "is worked out on the graphics card, where";
        if p.collision.on {
            left_out.push(format!("the emitter {name:?} {there} particles don't hit the level: its Collision is left out (Simulate On: Processor for it)"));
        }
        if !self.starts.is_empty() {
            left_out.push(format!("the emitter {name:?} {there} particles start nothing: its Starts are left out (Simulate On: Processor for them)"));
        }
        let keys = [p.size_over_life.len(), p.color_over_life.len(), p.speed_over_life.len()];
        if keys.iter().any(|count| *count > MOST_KEYS_ON_GRAPHICS_CARD) {
            left_out.push(format!("the emitter {name:?} {there} only the first {MOST_KEYS_ON_GRAPHICS_CARD} keys of each of Size, Colour and Speed over life are used"));
        }
        let life = p.life[0].max(p.life[1]).max(0.0);
        if p.rate.max(0.0) * life + p.burst as f32 > MOST_ON_GRAPHICS_CARD as f32 {
            left_out.push(format!("the emitter {name:?} {there} at most {MOST_ON_GRAPHICS_CARD} are out at once: past it, the oldest go as new ones come"));
        }
        left_out
    }

    /// Its settings with its [`bindings`](Self::bindings) in, `value` giving each
    /// parameter's value by name (as [`ParticleSystem::value_of`]); one with none, or of
    /// the other kind, or not a number, counts for nothing. Numbers below 0 count as 0.
    pub fn bound_settings(&self, value: &dyn Fn(&str) -> Option<ParameterValue>) -> Cow<'_, Particles> {
        if self.bindings.is_empty() {
            return Cow::Borrowed(&self.particles);
        }
        let mut p = self.particles.clone();
        for binding in &self.bindings {
            match (binding.setting, value(&binding.parameter)) {
                (EmitterSetting::Colour, Some(ParameterValue::Colour(tint))) if tint.iter().all(|c| c.is_finite()) => {
                    let times = |c: &mut [f32; 4]| (0..4).for_each(|i| c[i] *= tint[i].max(0.0));
                    times(&mut p.color);
                    times(&mut p.end_color);
                    p.color_over_life.iter_mut().for_each(|key| times(&mut key.color));
                }
                (setting, Some(ParameterValue::Number(times))) if !setting.takes_colour() && times.is_finite() => {
                    let times = times.max(0.0);
                    match setting {
                        EmitterSetting::Rate => p.rate *= times,
                        EmitterSetting::Burst => p.burst = (p.burst as f32 * times).round().min(u32::MAX as f32) as u32,
                        EmitterSetting::Life => p.life = p.life.map(|life| life * times),
                        EmitterSetting::Size => {
                            p.size = p.size.map(|size| size * times);
                            p.size_over_life.iter_mut().for_each(|key| key.value *= times);
                        }
                        EmitterSetting::Speed => {
                            p.speed = p.speed.map(|speed| speed * times);
                            p.spread *= times;
                        }
                        EmitterSetting::Colour => {}
                    }
                }
                _ => {}
            }
        }
        Cow::Owned(p)
    }
}

/// What happens to a particle that can start another emitter ([`EmitterStart`]).
/// Unreal: Niagara's Location (at its spawn), Death and Collision events; Unity: a
/// sub-emitter's Birth, Death and Collision.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ParticleEvent {
    /// As it's given off.
    Birth,
    /// As its life is over (not when it's cleared away by a reset), or it dies hitting
    /// the level.
    #[default]
    Death,
    /// As it hits the level, while its emitter's Collision is on
    /// ([`super::ParticleCollision`]); a bouncing one each time it bounces.
    Hit,
}

/// Each time one of an emitter's particles is born, dies or hits the level (`on`), the
/// emitter named `emitter` of the same system gives off `count` particles there, with
/// its own settings (its area around that place, speed, life, look), `chance` of the
/// times; or, with a `system`, that particle system is played there instead, once each
/// time (turned with the surface it hit, its up along the surface's normal), as game
/// code's `particles.spawn_at` plays one (at most [`super::MOST_PLAYED_A_FRAME`] a
/// frame and [`super::MOST_PLAYED`] at once). What it gives off can start others in
/// turn. Unreal: an Event Handler (Spawn Number, Spawned Particles) receiving a Death,
/// Location or Collision event, and a system spawned at a collision; Unity: a
/// sub-emitter (another particle system) with its Emit Probability.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EmitterStart {
    pub on: ParticleEvent,
    /// The name of the emitter that gives off particles there.
    pub emitter: String,
    /// The particle system (a `.particles.ron` file of `assets/`) played there in place of
    /// an emitter; none ("" too) plays nothing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub system: Option<String>,
    /// How many it gives off each time.
    pub count: u32,
    /// 0 to 1: how many times of each that it does, at random (1 every time).
    pub chance: f32,
}

impl Default for EmitterStart {
    fn default() -> Self {
        Self { on: ParticleEvent::Death, emitter: String::new(), system: None, count: 1, chance: 1.0 }
    }
}

impl EmitterStart {
    /// The particle system it plays, if it plays one.
    pub fn system_file(&self) -> Option<&str> {
        self.system.as_deref().filter(|file| !file.trim().is_empty())
    }
}

/// A number at a point of a particle's life: `at` 0 as it's given off, 1 as it dies.
/// Between two keys it goes in a straight line; before the first and after the last
/// it's theirs. Unreal: a key of a Niagara float curve over a particle's Normalized Age.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct LifeKey {
    pub at: f32,
    pub value: f32,
}

/// A colour (sRGB with alpha) at a point of a particle's life, as [`LifeKey`].
/// Unreal: a key of a Niagara colour curve over Normalized Age.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ColorKey {
    pub at: f32,
    pub color: [f32; 4],
}

impl ParticleSystem {
    /// As its file says it; an emitter's settings left out are a Particles object's own.
    pub fn from_text(text: &str) -> Result<Self, String> {
        ron::from_str(text).map_err(|e| e.to_string())
    }

    /// As its file has it, each emitter, its settings and their keys over life on lines of
    /// their own. [`from_text`](Self::from_text) reads it back the same.
    pub fn to_text(&self) -> String {
        let config = ron::ser::PrettyConfig::new().struct_names(false).depth_limit(5).indentor("    ".to_owned()).new_line("\n".to_owned());
        let mut text = ron::ser::to_string_pretty(self, config).unwrap_or_default();
        text.push('\n');
        text
    }

    /// The value of its parameter `name` as what plays it has it: `set` there (by game code,
    /// the level) if it's set to one of its kind, else its default; none if it has no
    /// such parameter.
    pub fn value_of(&self, name: &str, set: &[UserParameter]) -> Option<ParameterValue> {
        self.value_of_in(name, &[set])
    }

    /// As [`value_of`](Self::value_of), with values set in several places, each over the
    /// ones before it: the level's (Properties > Particles), then game code's. Unreal: a
    /// Niagara component's override parameters, set in its Details and by
    /// `SetVariableFloat`, over the system's defaults.
    pub fn value_of_in(&self, name: &str, sets: &[&[UserParameter]]) -> Option<ParameterValue> {
        let declared = &self.parameters.iter().find(|parameter| parameter.name == name)?.value;
        let of_its_kind = |parameter: &&UserParameter| parameter.name == name && parameter.value.same_kind(declared);
        let set = sets.iter().rev().find_map(|set| set.iter().rev().find(of_its_kind));
        Some(set.map_or(*declared, |parameter| parameter.value))
    }

    /// Gives the emitters' bindings that name the parameter `from` the name `to`: a
    /// parameter renamed, as what's bound to it should follow (as
    /// [`rename_starts`](Self::rename_starts) for emitters).
    pub fn rename_parameter(&mut self, from: &str, to: &str) {
        let bindings = self.emitters.iter_mut().flat_map(|emitter| &mut emitter.bindings);
        for binding in bindings.filter(|binding| binding.parameter == from) {
            binding.parameter = to.to_owned();
        }
    }

    /// Gives the emitters' starts that name `from` the name `to`: an emitter renamed, as
    /// what starts it should follow.
    pub fn rename_starts(&mut self, from: &str, to: &str) {
        let starts = self.emitters.iter_mut().flat_map(|emitter| &mut emitter.starts);
        for start in starts.filter(|start| start.system.is_none() && start.emitter == from) {
            start.emitter = to.to_owned();
        }
    }

    /// Whether the `nth` emitter's particles start, through its starts and theirs, more of
    /// its own (itself, or A starting B starting A): then it may never end. Emitters that
    /// are off start nothing and are started by nothing.
    fn starts_itself(&self, nth: usize) -> bool {
        // The emitters a start reaches, as the engine finds them: the first of the name.
        let emitters = |start: &EmitterStart| start.system.is_none().then(|| self.emitters.iter().position(|other| other.name == start.emitter)).flatten();
        let reached = |from: usize| self.emitters[from].starts.iter().filter_map(emitters).filter(|at| self.emitters[*at].on);
        let (mut seen, mut to_visit) = (vec![false; self.emitters.len()], reached(nth).collect::<Vec<_>>());
        while let Some(at) = to_visit.pop() {
            if at == nth {
                return true;
            }
            if !std::mem::replace(&mut seen[at], true) {
                to_visit.extend(reached(at));
            }
        }
        false
    }

    /// What in it won't work as it seems, in words.
    pub fn problems(&self) -> Vec<String> {
        let mut problems = Vec::new();
        for (nth, parameter) in self.parameters.iter().enumerate() {
            if self.parameters[..nth].iter().any(|other| other.name == parameter.name) {
                problems.push(format!("two parameters are called {:?}: only the first is used", parameter.name));
            }
        }
        for (nth, emitter) in self.emitters.iter().enumerate() {
            if self.emitters[..nth].iter().any(|other| other.name == emitter.name) {
                problems.push(format!("two emitters are called {:?}: what starts one of them starts the first", emitter.name));
            }
            for start in &emitter.starts {
                if start.system.is_some() {
                    if start.system_file().is_none() {
                        problems.push(format!("a start of the emitter {:?} plays no particle system: choose one", emitter.name));
                    }
                } else {
                    match self.emitters.iter().find(|other| other.name == start.emitter) {
                        None => problems.push(format!("the emitter {:?} starts {:?}, which isn't an emitter of this system", emitter.name, start.emitter)),
                        Some(other) if other.particles.simulate_on == SimulateOn::GraphicsCard => problems.push(format!(
                            "the emitter {:?} starts {:?}, which is worked out on the graphics card, where nothing is started: it gives off nothing there (Simulate On: Processor for it)",
                            emitter.name, start.emitter
                        )),
                        Some(_) => {}
                    }
                }
            }
            problems.extend(emitter.left_out_on_graphics_card());
            if emitter.on && self.starts_itself(nth) {
                problems.push(format!("the emitter {:?} starts itself, through its starts, so it gives off more and more and may never end", emitter.name));
            }
            for binding in &emitter.bindings {
                match self.parameters.iter().find(|parameter| parameter.name == binding.parameter) {
                    None => problems.push(format!("the emitter {:?} uses the parameter {:?}, which this system doesn't have", emitter.name, binding.parameter)),
                    Some(parameter) if matches!(parameter.value, ParameterValue::Colour(_)) != binding.setting.takes_colour() => {
                        let kind = if binding.setting.takes_colour() { "a colour" } else { "a number" };
                        problems.push(format!("the emitter {:?}'s {:?} uses the parameter {:?}, which isn't {kind}", emitter.name, binding.setting, binding.parameter));
                    }
                    Some(_) => {}
                }
            }
            if emitter.particles.system.is_some() {
                problems.push(format!("the emitter {:?} names a particle system of its own, which isn't played", emitter.name));
            }
            if !emitter.particles.parameter_values.is_empty() {
                problems.push(format!("the emitter {:?} has parameter values of its own, which aren't used: what plays the system sets them", emitter.name));
            }
            let p = &emitter.particles;
            if emitter.on && p.burst > 0 && p.rate <= 0.0 && p.duration <= 0.0 {
                // It's on for ever with nothing more to give off: never done.
                problems.push(format!("the emitter {:?} gives off only its burst and has no Gives off for, so a spawned one never goes away: give it one", emitter.name));
            }
        }
        problems
    }

    /// Played, it gives off particles for ever: one of its emitters that's on repeats, or
    /// gives off particles with no Gives off for (only deactivating it ends it).
    pub fn never_ends(&self) -> bool {
        let endless = |p: &Particles| !p.gives_off_nothing() && (p.repeat || p.duration <= 0.0);
        self.emitters.iter().any(|emitter| emitter.on && endless(&emitter.particles))
    }

    /// The particle systems its emitters that are on play through their starts.
    pub fn systems_played(&self) -> Vec<&str> {
        let starts = self.emitters.iter().filter(|emitter| emitter.on).flat_map(|emitter| &emitter.starts);
        let mut files: Vec<&str> = Vec::new();
        for file in starts.filter_map(EmitterStart::system_file) {
            if !files.contains(&file) {
                files.push(file);
            }
        }
        files
    }

    /// What won't work in the particle systems its starts play ([`EmitterStart::system`]),
    /// in words: one that can't be read, and one that plays this one again through its own
    /// starts (or plays one that does), which would give off more and more. `file` is its
    /// own (in `assets/`); `read` gives another as its file has it, none if it can't be
    /// read.
    pub fn problems_playing(&self, file: &str, read: &mut dyn FnMut(&str) -> Option<ParticleSystem>) -> Vec<String> {
        let mut problems = Vec::new();
        let (mut seen, mut to_visit): (Vec<String>, Vec<String>) = (Vec::new(), self.systems_played().into_iter().map(str::to_owned).collect());
        let mut again = false;
        while let Some(other) = to_visit.pop() {
            if other == file {
                again = true;
                continue;
            }
            if seen.contains(&other) {
                continue;
            }
            seen.push(other.clone());
            match read(&other) {
                Some(system) => {
                    if system.never_ends() && self.systems_played().contains(&other.as_str()) {
                        problems.push(format!(
                            "it plays {other:?}, which never ends (an emitter of it repeats, or has no Gives off for): each one played stays until this one starts again or play starts or stops, at most {} at once",
                            super::MOST_PLAYED
                        ));
                    }
                    to_visit.extend(system.systems_played().into_iter().map(str::to_owned));
                }
                // Only said of what it plays itself.
                None if self.systems_played().contains(&other.as_str()) => problems.push(format!("it plays {other:?}, which can't be read")),
                None => {}
            }
        }
        if again {
            problems.push("it plays itself again through the particle systems its starts play, so it may give off more and more".to_owned());
        }
        problems
    }
}

/// The value of `keys` at `t` of a life (0 to 1), as [`LifeKey`] says; none without
/// keys. They needn't be in order.
pub fn number_at(keys: &[LifeKey], t: f32) -> Option<f32> {
    curve_at(keys.iter().map(|key| (key.at, key.value)), t, |a, b, s| a + (b - a) * s)
}

/// The colour of `keys` at `t`, as [`number_at`]; each of R, G, B and A in a straight
/// line between two keys. (The engine draws them in linear colours: see `particles`.)
pub fn color_at(keys: &[ColorKey], t: f32) -> Option<[f32; 4]> {
    curve_at(keys.iter().map(|key| (key.at, key.color)), t, |a, b, s| std::array::from_fn(|i| a[i] + (b[i] - a[i]) * s))
}

/// The last key at or before `t` and the first after it, and the value between them.
pub(crate) fn curve_at<T: Copy>(keys: impl Iterator<Item = (f32, T)>, t: f32, between: impl Fn(T, T, f32) -> T) -> Option<T> {
    let (mut before, mut after): (Option<(f32, T)>, Option<(f32, T)>) = (None, None);
    for (at, value) in keys {
        if !at.is_finite() {
            continue;
        }
        if at <= t {
            if before.is_none_or(|(was, _)| at >= was) {
                before = Some((at, value));
            }
        } else if after.is_none_or(|(was, _)| at < was) {
            after = Some((at, value));
        }
    }
    match (before, after) {
        (Some((from, a)), Some((to, b))) => Some(between(a, b, ((t - from) / (to - from)).clamp(0.0, 1.0))),
        (Some((_, a)), None) | (None, Some((_, a))) => Some(a),
        (None, None) => None,
    }
}

/// The particle system files read, by the path they were asked for by, with when each
/// was last changed: read once, and in the editor again when changed. One that can't
/// be read is kept as why, said in the log once.
#[derive(Resource, Default)]
pub(crate) struct ParticleSystems {
    read: HashMap<String, (Result<Arc<ParticleSystem>, String>, Option<SystemTime>)>,
    /// When it last looked for changes, in real seconds.
    looked: f32,
}

impl ParticleSystems {
    /// `file` (in `assets/`) as read; read now if it hasn't been.
    pub(crate) fn read(&mut self, file: &str) -> Result<Arc<ParticleSystem>, String> {
        if let Some((read, _)) = self.read.get(file) {
            return read.clone();
        }
        let stamp = changed_at(file);
        let read = read_file(file).map(Arc::new);
        if let Err(why) = &read {
            warn!("Particle system: {why}");
        }
        self.read.insert(file.to_owned(), (read.clone(), stamp));
        read
    }

    /// How many emitters `file` has (none if it can't be read); read now if it hasn't been.
    pub(crate) fn emitters_in(&mut self, file: &str) -> usize {
        if let Some((read, _)) = self.read.get(file) {
            return read.as_ref().map_or(0, |system| system.emitters.len());
        }
        self.read(file).map_or(0, |system| system.emitters.len())
    }

    /// `file` plays as `system` from now, until its file changes again ([`super::play_edited`]).
    pub(crate) fn set(&mut self, file: &str, system: ParticleSystem) {
        // As it's on the disk now: written later, it's read again (the same).
        let stamp = self.read.get(file).map_or_else(|| changed_at(file), |(_, stamp)| *stamp);
        self.read.insert(file.to_owned(), (Ok(Arc::new(system)), stamp));
    }

    /// `file` as read already; none if it wasn't, or couldn't be.
    pub(crate) fn get(&self, file: &str) -> Option<&ParticleSystem> {
        self.read.get(file).and_then(|(read, _)| read.as_ref().ok()).map(|read| &**read)
    }
}

fn changed_at(file: &str) -> Option<SystemTime> {
    std::fs::metadata(crate::asset_root().join(file)).and_then(|facts| facts.modified()).ok()
}

/// `file` (in `assets/`) read, its problems said in the log.
fn read_file(file: &str) -> Result<ParticleSystem, String> {
    let path = crate::asset_root().join(file);
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let system = ParticleSystem::from_text(&text).map_err(|e| format!("{file}: {e}"))?;
    let mut read_other = |other: &str| std::fs::read_to_string(crate::asset_root().join(other)).ok().and_then(|text| ParticleSystem::from_text(&text).ok());
    for problem in system.problems().into_iter().chain(system.problems_playing(file, &mut read_other)) {
        warn!("Particle system {file}: {problem}");
    }
    Ok(system)
}

/// In the editor (whose files are watched), a file read that's changed (saved, or made
/// since it was missing) is read again: what plays it goes on with it from the next
/// frame. One that can't be read now is said once, and plays as it was.
pub(crate) fn read_changed_files(time: Res<Time<Real>>, server: Option<Res<AssetServer>>, mut files: ResMut<ParticleSystems>) {
    if !server.is_some_and(|server| server.watching_for_changes()) {
        return;
    }
    let now = time.elapsed_secs();
    if now - files.looked < LOOK_EVERY {
        return;
    }
    files.looked = now;
    let changed: Vec<(String, Option<SystemTime>)> = files
        .read
        .iter()
        .map(|(file, (_, stamp))| (file.clone(), *stamp, changed_at(file)))
        .filter(|(_, was, is)| was != is)
        .map(|(file, _, is)| (file, is))
        .collect();
    for (file, stamp) in changed {
        let Some((read, was)) = files.read.get_mut(&file) else { continue };
        *was = stamp;
        match read_file(&file) {
            Ok(system) => *read = Ok(Arc::new(system)),
            Err(why) if read.is_ok() => warn!("Particle system, read again: {why}; it plays on as it was"),
            Err(why) => *read = Err(why),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_give_straight_lines_between_them_in_any_order() {
        let keys = [LifeKey { at: 1.0, value: 0.0 }, LifeKey { at: 0.0, value: 1.0 }, LifeKey { at: 0.25, value: 3.0 }];
        assert_eq!(number_at(&keys, 0.0), Some(1.0));
        assert_eq!(number_at(&keys, 0.125), Some(2.0));
        assert_eq!(number_at(&keys, 0.25), Some(3.0));
        assert_eq!(number_at(&keys, 0.625), Some(1.5));
        assert_eq!(number_at(&keys, 2.0), Some(0.0), "the last's after it");
        assert_eq!(number_at(&keys[2..], -1.0), Some(3.0), "the first's before it");
        assert_eq!(number_at(&[], 0.5), None);
        assert_eq!(number_at(&[LifeKey { at: f32::NAN, value: 9.0 }], 0.5), None, "a key at no point counts for nothing");
        let colours = [ColorKey { at: 0.0, color: [1.0, 1.0, 1.0, 1.0] }, ColorKey { at: 1.0, color: [1.0, 0.0, 0.0, 0.0] }];
        assert_eq!(color_at(&colours, 0.5), Some([1.0, 0.5, 0.5, 0.5]));
    }

    #[test]
    fn a_file_reads_back_as_written_and_settings_left_out_are_a_particles_objects() {
        let system = ParticleSystem {
            emitters: vec![
                Emitter { name: "Sparks".into(), particles: Particles { burst: 30, duration: 0.5, ..Particles::sparks() }, ..default() },
                Emitter {
                    name: "Smoke".into(),
                    on: false,
                    particles: Particles {
                        size_over_life: vec![LifeKey { at: 0.0, value: 0.1 }, LifeKey { at: 1.0, value: 0.8 }],
                        color_over_life: vec![ColorKey { at: 0.5, color: [0.2, 0.2, 0.2, 0.5] }],
                        speed_over_life: vec![LifeKey { at: 1.0, value: 0.0 }],
                        ..Particles::smoke()
                    },
                    ..default()
                },
            ],
            parameters: vec![UserParameter { name: "Amount".into(), value: ParameterValue::Number(1.0) }],
        };
        let text = system.to_text();
        assert_eq!(ParticleSystem::from_text(&text).unwrap(), system, "{text}");
        assert!(text.contains("\n                    (at: 0.0, value: 0.1),\n") && text.contains("life: (") && text.contains("color: (0.2, 0.2, 0.2, 0.5)"), "a key a line, pairs on one: {text}");
        let short = ParticleSystem::from_text("(emitters: [(name: \"Puff\", particles: (rate: 3.0))])").unwrap();
        assert_eq!(short.emitters[0].particles, Particles { rate: 3.0, ..Particles::default() });
        assert!(short.emitters[0].on, "on unless it says");
        assert!(ParticleSystem::from_text("(emitters: [").is_err());
        let naming = ParticleSystem { emitters: vec![Emitter { particles: Particles { system: Some("Other.particles.ron".into()), ..default() }, ..default() }], ..default() };
        assert_eq!(naming.problems().len(), 1);
        let values = vec![UserParameter { name: "Amount".into(), value: ParameterValue::Number(2.0) }];
        let valued = ParticleSystem { emitters: vec![Emitter { particles: Particles { parameter_values: values, ..default() }, ..default() }], ..default() };
        assert!(valued.problems()[0].contains("parameter values of its own"), "{:?}", valued.problems());
        assert!(system.problems().is_empty(), "a burst that gives off for a time is done once that's over");
    }

    #[test]
    fn a_burst_with_no_time_to_give_off_for_is_said_to_never_end() {
        let burst = |rate: f32, duration: f32, on: bool| ParticleSystem {
            emitters: vec![Emitter { name: "Pop".into(), on, particles: Particles { rate, burst: 20, duration, ..Particles::sparks() }, ..default() }],
            ..default()
        };
        let problems = burst(0.0, 0.0, true).problems();
        assert_eq!(problems.len(), 1);
        assert!(problems[0].contains("\"Pop\" gives off only its burst") && problems[0].contains("never goes away"), "{problems:?}");
        assert!(burst(0.0, 0.5, true).problems().is_empty(), "with a time");
        assert!(burst(10.0, 0.0, true).problems().is_empty(), "a steady one is meant to go on");
        assert!(burst(0.0, 0.0, false).problems().is_empty(), "off, it plays nothing");
    }

    /// Starts: read back as written (left out where there are none), following a rename,
    /// and those that name no emitter or their own said.
    #[test]
    fn starts_read_back_follow_a_rename_and_what_cant_work_is_said() {
        let text = r#"(emitters: [
            (name: "Sparks", particles: (rate: 0.0, burst: 5, duration: 0.2), starts: [(on: Death, emitter: "Puffs", chance: 0.5)]),
            (name: "Puffs", particles: (rate: 0.0)),
        ])"#;
        let mut system = ParticleSystem::from_text(text).unwrap();
        assert_eq!(system.emitters[0].starts, [EmitterStart { on: ParticleEvent::Death, emitter: "Puffs".into(), count: 1, chance: 0.5, system: None }], "count 1 unless it says");
        assert_eq!(ParticleSystem::from_text(&system.to_text()).unwrap(), system);
        assert!(!system.to_text().contains("starts: []"), "none, left out");
        assert!(system.problems().is_empty(), "{:?}", system.problems());
        system.emitters[1].name = "Wisps".into();
        system.rename_starts("Puffs", "Wisps");
        assert_eq!(system.emitters[0].starts[0].emitter, "Wisps");
        system.emitters[0].starts.push(EmitterStart { on: ParticleEvent::Birth, emitter: "Gone".into(), ..default() });
        system.emitters[1].starts.push(EmitterStart { emitter: "Wisps".into(), ..default() });
        let problems = system.problems();
        assert_eq!(problems.len(), 2, "{problems:?}");
        assert!(problems[0].contains("\"Gone\", which isn't an emitter") && problems[1].contains("\"Wisps\" starts itself"), "{problems:?}");
        // A loop through another: Sparks starts Wisps, which starts Sparks; both said.
        system.emitters[1].starts[0].emitter = "Sparks".into();
        system.emitters[0].starts.remove(1);
        let problems = system.problems();
        assert_eq!(problems.len(), 2, "{problems:?}");
        assert!(problems[0].contains("\"Sparks\" starts itself, through its starts") && problems[1].contains("\"Wisps\" starts itself"), "{problems:?}");
        // A chain that ends isn't a loop; two emitters of one name are said.
        system.emitters[1].starts.clear();
        system.emitters.push(Emitter { name: "Wisps".into(), ..default() });
        let problems = system.problems();
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(problems[0].contains("two emitters are called \"Wisps\""), "{problems:?}");
    }

    /// A Hit start and one playing another particle system read back; an emitter that's
    /// off is no loop; a system played that can't be read, or that plays this one again,
    /// is said.
    #[test]
    fn starts_that_play_particle_systems_and_their_loops_are_said() {
        let text = r#"(emitters: [
            (name: "Sparks", particles: (rate: 0.0, burst: 5, duration: 0.2), starts: [(on: Hit, system: Some("Splash.particles.ron"))]),
            (name: "Off", on: false, particles: (rate: 0.0), starts: [(emitter: "Off")]),
        ])"#;
        let system = ParticleSystem::from_text(text).unwrap();
        let start = &system.emitters[0].starts[0];
        assert_eq!((start.on, start.system_file()), (ParticleEvent::Hit, Some("Splash.particles.ron")));
        assert_eq!(ParticleSystem::from_text(&system.to_text()).unwrap(), system);
        assert!(system.problems().is_empty(), "an emitter that's off starts nothing, so no loop: {:?}", system.problems());
        assert_eq!(system.systems_played(), ["Splash.particles.ron"]);
        // Splash plays Sparks' file again: a loop through two files; one that isn't there is said.
        let splash = ParticleSystem::from_text(r#"(emitters: [(name: "Bits", particles: (rate: 0.0, burst: 2, duration: 0.1), starts: [(on: Death, system: Some("Sparks.particles.ron"))])])"#).unwrap();
        let mut read = |file: &str| (file == "Splash.particles.ron").then(|| splash.clone());
        let problems = system.problems_playing("Sparks.particles.ron", &mut read);
        assert!(problems.len() == 1 && problems[0].contains("plays itself again"), "{problems:?}");
        assert!(system.problems_playing("Other.particles.ron", &mut read).is_empty(), "not a loop of its own");
        let problems = system.problems_playing("Sparks.particles.ron", &mut |_| None);
        assert!(problems.len() == 1 && problems[0].contains("\"Splash.particles.ron\", which can't be read"), "{problems:?}");
        // One chosen to play a system with none yet is said.
        let mut none = system.clone();
        none.emitters[0].starts[0].system = Some(String::new());
        assert!(none.problems()[0].contains("plays no particle system"), "{:?}", none.problems());
        assert!(none.systems_played().is_empty());
    }

    /// A played system that never ends (a steady emitter, one that repeats) is said; one
    /// that ends isn't.
    #[test]
    fn a_played_system_that_never_ends_is_said() {
        let player = ParticleSystem::from_text(r#"(emitters: [(name: "Sparks", starts: [(on: Death, system: Some("Puff.particles.ron"))])])"#).unwrap();
        let puff = |text: &str| ParticleSystem::from_text(text).unwrap();
        let steady = puff(r#"(emitters: [(name: "Smoke", particles: (rate: 5.0))])"#);
        let repeats = puff(r#"(emitters: [(name: "Pop", particles: (rate: 0.0, burst: 3, duration: 0.5, repeat: true))])"#);
        let ends = puff(r#"(emitters: [(name: "Pop", particles: (rate: 0.0, burst: 3, duration: 0.5)), (name: "Started", particles: (rate: 0.0))])"#);
        let off = puff(r#"(emitters: [(name: "Smoke", on: false, particles: (rate: 5.0))])"#);
        for (system, endless) in [(&steady, true), (&repeats, true), (&ends, false), (&off, false)] {
            assert_eq!(system.never_ends(), endless, "{system:?}");
            let problems = player.problems_playing("Player.particles.ron", &mut |_| Some(system.clone()));
            assert_eq!(problems.iter().any(|problem| problem.contains("\"Puff.particles.ron\", which never ends")), endless, "{problems:?}");
        }
    }

    /// What an emitter on the graphics card can't do there is said, and a start of it.
    #[test]
    fn what_the_graphics_card_leaves_out_is_said() {
        let text = r#"(emitters: [
            (name: "Rain", particles: (rate: 200000.0, life: (1.0, 1.0), simulate_on: GraphicsCard, collision: (on: true),
                size_over_life: [(at: 0.0, value: 1.0), (at: 0.1, value: 1.0), (at: 0.2, value: 1.0), (at: 0.3, value: 1.0), (at: 0.4, value: 1.0),
                    (at: 0.5, value: 1.0), (at: 0.6, value: 1.0), (at: 0.7, value: 1.0), (at: 0.8, value: 1.0)]),
                starts: [(on: Death, emitter: "Splash")]),
            (name: "Splash", particles: (rate: 0.0, simulate_on: GraphicsCard)),
            (name: "Snow", particles: (rate: 100.0, simulate_on: GraphicsCard)),
        ])"#;
        let system = ParticleSystem::from_text(text).unwrap();
        let said = system.problems().join("\n");
        for words in ["\"Rain\" is worked out on the graphics card, where particles don't hit the level", "\"Rain\" is worked out on the graphics card, where particles start nothing", "only the first 8 keys", "at most 131072 are out at once", "\"Rain\" starts \"Splash\", which is worked out on the graphics card, where nothing is started"] {
            assert!(said.contains(words), "{words:?} in {said}");
        }
        assert_eq!(system.problems().len(), 5, "nothing of Snow, nor of Splash itself: {said}");
        assert!(system.emitters[2].left_out_on_graphics_card().is_empty());
        let mut on_processor = system.emitters[0].clone();
        on_processor.particles.simulate_on = SimulateOn::Processor;
        assert!(on_processor.left_out_on_graphics_card().is_empty());
        // Written only when it's on the graphics card.
        assert!(system.to_text().contains("simulate_on: GraphicsCard"));
        assert!(!ParticleSystem { emitters: vec![on_processor], ..default() }.to_text().contains("simulate_on"));
    }

    /// Parameters read back; bound settings are scaled by the value set (of its kind) or
    /// the default; unbound ones and a system without bindings stay as they are; what
    /// can't work is said.
    #[test]
    fn user_parameters_scale_the_settings_bound_to_them() {
        let text = r#"(
            parameters: [(name: "Amount", value: Number(2.0)), (name: "Tint", value: Colour((1.0, 0.5, 0.0, 1.0)))],
            emitters: [(
                name: "Sparks",
                particles: (rate: 10.0, burst: 5, life: (1.0, 2.0), size: (0.1, 0.2), speed: (0.0, 1.0, 0.0), spread: 0.5, color: (1.0, 1.0, 1.0, 1.0), end_color: (0.5, 0.5, 0.5, 0.0),
                    size_over_life: [(at: 0.0, value: 0.3)], color_over_life: [(at: 0.0, color: (1.0, 1.0, 1.0, 0.5))]),
                bindings: [(setting: Rate, parameter: "Amount"), (setting: Burst, parameter: "Amount"), (setting: Life, parameter: "Amount"),
                    (setting: Size, parameter: "Amount"), (setting: Speed, parameter: "Amount"), (setting: Colour, parameter: "Tint")],
            )],
        )"#;
        let system = ParticleSystem::from_text(text).unwrap();
        assert_eq!(ParticleSystem::from_text(&system.to_text()).unwrap(), system);
        assert!(system.problems().is_empty(), "{:?}", system.problems());
        let emitter = &system.emitters[0];
        let none: &[UserParameter] = &[];
        let defaults = emitter.bound_settings(&|name| system.value_of(name, none));
        let p = &*defaults;
        assert_eq!((p.rate, p.burst, p.life, p.size, p.speed, p.spread), (20.0, 10, [2.0, 4.0], [0.2, 0.4], [0.0, 2.0, 0.0], 1.0), "twice, by the default");
        assert_eq!((p.size_over_life[0].value, p.color, p.end_color, p.color_over_life[0].color), (0.6, [1.0, 0.5, 0.0, 1.0], [0.5, 0.25, 0.0, 0.0], [1.0, 0.5, 0.0, 0.5]));
        assert_eq!((p.gravity, p.drag, p.add), (emitter.particles.gravity, emitter.particles.drag, emitter.particles.add), "the others as they are");
        // Set: a number of its kind counts, a colour given for a number doesn't; 0 gives none.
        let set = [UserParameter { name: "Amount".into(), value: ParameterValue::Colour([9.0; 4]) }, UserParameter { name: "Amount".into(), value: ParameterValue::Number(0.0) }];
        assert_eq!(system.value_of("Amount", &set), Some(ParameterValue::Number(0.0)));
        assert_eq!(system.value_of("Amount", &set[..1]), Some(ParameterValue::Number(2.0)), "not its kind: the default");
        assert_eq!(system.value_of("Nothing", &set), None);
        let p = emitter.bound_settings(&|name| system.value_of(name, &set));
        assert_eq!((p.rate, p.burst, p.life), (0.0, 0, [0.0, 0.0]));
        let below = [UserParameter { name: "Amount".into(), value: ParameterValue::Number(-3.0) }];
        assert_eq!(emitter.bound_settings(&|name| system.value_of(name, &below)).rate, 0.0, "below 0 counts as 0");
        let silly = [UserParameter { name: "Amount".into(), value: ParameterValue::Number(f32::NAN) }];
        assert_eq!(emitter.bound_settings(&|name| system.value_of(name, &silly)).rate, 10.0, "not a number counts for nothing");
        assert!(matches!(Emitter::default().bound_settings(&|_| None), Cow::Borrowed(_)), "nothing bound: its own");
        // A binding to no parameter, one of the other kind, two of one name: said.
        let mut wrong = system.clone();
        wrong.emitters[0].bindings = vec![
            ParameterBinding { setting: EmitterSetting::Rate, parameter: "Gone".into() },
            ParameterBinding { setting: EmitterSetting::Rate, parameter: "Tint".into() },
            ParameterBinding { setting: EmitterSetting::Colour, parameter: "Amount".into() },
        ];
        wrong.parameters.push(UserParameter { name: "Tint".into(), value: ParameterValue::Number(1.0) });
        let problems = wrong.problems();
        assert_eq!(problems.len(), 4, "{problems:?}");
        assert!(problems[0].contains("two parameters are called \"Tint\""), "{problems:?}");
        assert!(problems[1].contains("uses the parameter \"Gone\", which this system doesn't have"), "{problems:?}");
        assert!(problems[2].contains("Rate uses the parameter \"Tint\", which isn't a number"), "{problems:?}");
        assert!(problems[3].contains("Colour uses the parameter \"Amount\", which isn't a colour"), "{problems:?}");
        assert_eq!(wrong.emitters[0].bound_settings(&|name| wrong.value_of(name, none)).rate, 10.0, "they count for nothing");
        assert!(!ParticleSystem::default().to_text().contains("parameters"), "none, left out");
        // The level's value under game code's; another kind in either counts for nothing.
        let level = [UserParameter { name: "Amount".into(), value: ParameterValue::Number(3.0) }];
        let game = [UserParameter { name: "Amount".into(), value: ParameterValue::Number(0.5) }];
        assert_eq!(system.value_of_in("Amount", &[&level, none]), Some(ParameterValue::Number(3.0)));
        assert_eq!(system.value_of_in("Amount", &[&level, &game]), Some(ParameterValue::Number(0.5)), "game code's over the level's");
        assert_eq!(system.value_of_in("Amount", &[none, &set[..1]]), Some(ParameterValue::Number(2.0)), "not its kind: the default");
        assert_eq!(system.value_of_in("Amount", &[&level, &set[..1]]), Some(ParameterValue::Number(3.0)), "not its kind: the level's");
        // Renamed, its bindings follow; others stay.
        let mut renamed = system.clone();
        renamed.rename_parameter("Amount", "Count");
        let bound: Vec<&str> = renamed.emitters[0].bindings.iter().map(|binding| binding.parameter.as_str()).collect();
        assert_eq!(bound, ["Count", "Count", "Count", "Count", "Count", "Tint"]);
    }
}
