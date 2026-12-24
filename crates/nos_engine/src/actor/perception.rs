//! What an object senses: pawns it sees and noises it hears, with its class told as
//! something is sensed and lost, like Unreal's `UAIPerceptionComponent` with its sight
//! and hearing senses (`UAISenseConfig_Sight`, `UAISenseConfig_Hearing`) and
//! `OnTargetPerceptionUpdated` (rule 14).
//!
//! - Set per object in Properties > Perception ([`Perception`], saved with the level),
//!   or from code ([`PerceptionGroup`]) until play stops.
//! - **Sight** looks from the object's eyes (a character's eye height) the way it faces,
//!   at every pawn but its own: one is seen within the view angle either way from
//!   straight ahead, within the sight distance (once seen, the losing distance), with a
//!   clear line to it if it needs one, and, if it needs light, lit enough there
//!   ([`LightGroup::brightness_at`](super::group::LightGroup::brightness_at)): in the
//!   dark only within the dark distance. Asked after the frame's movement.
//! - **Hearing** is item 42's: its range and share through walls go into the object's
//!   [`Hearing`] as play starts (unless code set them first), so `on_noise_heard` comes
//!   too. Each noise heard is sensed; its maker is lost when nothing more is heard of it
//!   for the hearing's Remembers For.
//! - The class is told [`Actor::on_perception_changed`](super::Actor::on_perception_changed)
//!   with a [`Stimulus`]; what it knows stays until play stops or `forget_all`.
//! - None of it knows about a mechanic: a monster that searches and chases is game
//!   code built from it (rule 13).
//!
//! Guide: `docs/manual/ActorContext.md`, "perception" (for now `docs/DOCS_TODO.md`).

use bevy::prelude::*;
use serde::{Deserialize, Serialize};

use super::{attach::is_there, call_actor, group::PerceptionGroup, looking::root_of, world_transform, ActorContext, Call, Hearing, Noise, PlaySet, StopSet};
use crate::{
    character::{Character, Pawn},
    EngineMode,
};

pub(super) fn build(app: &mut App) {
    app.add_systems(Update, start_perceiving.in_set(PlaySet::Begin))
        .add_systems(Update, perceive.in_set(PlaySet::Hits).after(super::hearing::tell_noises))
        .add_systems(OnExit(EngineMode::Playing), forget_perceiving.in_set(StopSet::Cleanup));
}

/// One of the senses. Unreal: a `UAISense` class (`UAISense_Sight`, `UAISense_Hearing`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[repr(u32)]
pub enum Sense {
    #[default]
    Sight = 0,
    Hearing = 1,
}

impl Sense {
    /// From its number (C++'s `nos::Sense`); `None` for one there isn't.
    pub(crate) fn from_number(number: u32) -> Option<Self> {
        match number {
            0 => Some(Self::Sight),
            1 => Some(Self::Hearing),
            _ => None,
        }
    }
}

/// How an object sees. Unreal: `UAISenseConfig_Sight`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SightSense {
    /// Metres within which it sees a pawn (Unreal: Sight Radius).
    pub distance: f32,
    /// Metres within which it keeps seeing one it sees (Unreal: Lose Sight Radius);
    /// never less than `distance`.
    pub lose_distance: f32,
    /// Degrees either way from straight ahead that it sees (Unreal: Peripheral Vision
    /// Half Angle); 180 all round.
    pub angle: f32,
    /// Only with nothing solid between its eyes and the pawn (what blocks Sight).
    pub line_of_sight: bool,
    /// How lit a pawn must be (its middle: [`LightGroup::brightness_at`]) to be seen
    /// as far as `distance`; less light, less far, down to `dark_distance` in the
    /// dark. 0: light makes no difference.
    ///
    /// [`LightGroup::brightness_at`]: super::group::LightGroup::brightness_at
    pub needs_light: f32,
    /// Metres within which it sees a pawn in the dark, when it needs light.
    pub dark_distance: f32,
}

impl Default for SightSense {
    fn default() -> Self {
        Self { distance: 15.0, lose_distance: 18.0, angle: 60.0, line_of_sight: true, needs_light: 0.0, dark_distance: 2.0 }
    }
}

impl SightSense {
    /// Numbers in range: none below 0, no angle past 180, what isn't a number as the default.
    pub fn clamped(self) -> Self {
        let usual = Self::default();
        let metres = |v: f32, or: f32| if v.is_finite() { v.max(0.0) } else { or };
        Self {
            distance: metres(self.distance, usual.distance),
            lose_distance: metres(self.lose_distance, usual.lose_distance),
            angle: if self.angle.is_finite() { self.angle.clamp(0.0, 180.0) } else { usual.angle },
            line_of_sight: self.line_of_sight,
            needs_light: metres(self.needs_light, 0.0),
            dark_distance: metres(self.dark_distance, usual.dark_distance),
        }
    }
}

/// How an object hears, for perception. Its range and share through walls are
/// item 42's [`Hearing`], put into it as play starts. Unreal: `UAISenseConfig_Hearing`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HearingSense {
    /// Metres within which it hears a noise of loudness 1 with nothing solid between
    /// ([`Hearing::range`]; Unreal: Hearing Range).
    pub range: f32,
    /// How much of that is left with something solid between, 0 to 1
    /// ([`Hearing::through_walls`]).
    pub through_walls: f32,
    /// Seconds after the last noise heard from something that it's lost (Unreal: the
    /// sense's Max Age).
    pub remember_for: f32,
}

impl Default for HearingSense {
    fn default() -> Self {
        Self { range: 10.0, through_walls: 1.0, remember_for: 3.0 }
    }
}

impl HearingSense {
    /// Numbers in range, what isn't a number as the default.
    pub fn clamped(self) -> Self {
        let usual = Self::default();
        let positive = |v: f32, or: f32| if v.is_finite() { v.max(0.0) } else { or };
        Self {
            range: positive(self.range, usual.range),
            through_walls: if self.through_walls.is_finite() { self.through_walls.clamp(0.0, 1.0) } else { usual.through_walls },
            remember_for: positive(self.remember_for, usual.remember_for),
        }
    }
}

/// An object's senses as placed (Properties > Perception): each one it has, with its
/// settings. Unreal: an AI Perception component's Senses Config.
#[derive(Component, Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Perception {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sight: Option<SightSense>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hearing: Option<HearingSense>,
}

impl Perception {
    /// Neither sense: not written in the level.
    pub fn is_none(&self) -> bool {
        self.sight.is_none() && self.hearing.is_none()
    }
}

/// Something sensed, or lost, by one sense, as the class is told it
/// ([`Actor::on_perception_changed`](super::Actor::on_perception_changed)) and
/// [`PerceptionGroup::stimulus_of`] gives it. Unreal: `FAIStimulus`.
#[derive(Clone, Debug, PartialEq)]
pub struct Stimulus {
    /// What: the pawn seen, or the object that made the noise (it may be gone by now).
    pub what: Entity,
    pub sense: Sense,
    /// Sensed now; false once lost (Unreal: `WasSuccessfullySensed`).
    pub sensed: bool,
    /// Where: the middle of the pawn seen (lost: where it was last seen), or where
    /// the noise was made.
    pub at: Vec3,
    /// How strongly: 1 for sight, the noise's loudness for hearing.
    pub strength: f32,
    /// Seconds since it was last sensed (0 as it's told).
    pub age: f32,
    /// The noise's tag; empty for sight.
    pub tag: String,
}

/// What an object senses with while playing, and what it knows: from its
/// [`Perception`] as play starts, changed from code until play stops.
#[derive(Component, Clone, Debug, Default)]
pub(crate) struct Perceiving {
    sight: SightSense,
    sight_on: bool,
    /// Its `remember_for`; its range and share through walls are its [`Hearing`]'s
    /// while the sense is on, kept here while it's off.
    hearing: HearingSense,
    hearing_on: bool,
    known: Vec<Stimulus>,
}

impl Perceiving {
    fn from(placed: Option<&Perception>) -> Self {
        let placed = placed.cloned().unwrap_or_default();
        Self {
            sight: placed.sight.unwrap_or_default().clamped(),
            sight_on: placed.sight.is_some(),
            hearing: placed.hearing.unwrap_or_default().clamped(),
            hearing_on: placed.hearing.is_some(),
            known: Vec::new(),
        }
    }

    fn known(&self, what: Entity, sense: Sense) -> Option<&Stimulus> {
        self.known.iter().find(|s| s.what == what && s.sense == sense)
    }

    /// Writes down `stimulus` in place of what was known of it.
    fn note(&mut self, stimulus: Stimulus) {
        match self.known.iter_mut().find(|s| s.what == stimulus.what && s.sense == stimulus.sense) {
            Some(known) => *known = stimulus,
            None => self.known.push(stimulus),
        }
    }
}

/// `of`'s [`Perceiving`], made from its [`Perception`] if it has none yet (and its
/// [`Hearing`] from that, unless code gave it one first: then only a range it
/// didn't set, so a class that set just how much it hears through walls still
/// hears as far as Properties says). False if `of` is gone.
fn start(world: &mut World, of: Entity) -> bool {
    if !is_there(world, of) {
        return false;
    }
    if world.get::<Perceiving>(of).is_some() {
        return true;
    }
    let perceiving = Perceiving::from(world.get::<Perception>(of));
    let mut entity = world.entity_mut(of);
    if perceiving.hearing_on {
        match entity.get_mut::<Hearing>() {
            Some(mut hearing) if hearing.range <= 0.0 => hearing.range = perceiving.hearing.range,
            Some(_) => {}
            None => {
                entity.insert(Hearing { range: perceiving.hearing.range, through_walls: perceiving.hearing.through_walls });
            }
        }
    }
    entity.insert(perceiving);
    true
}

/// Objects placed with senses start perceiving as play starts (before their classes
/// begin), and those spawned later as they come.
fn start_perceiving(world: &mut World) {
    let mut new = world.query_filtered::<Entity, (With<Perception>, Without<Perceiving>)>();
    let new: Vec<Entity> = new.iter(world).collect();
    for of in new {
        start(world, of);
    }
}

/// What was set and sensed lasts until play stops.
fn forget_perceiving(mut commands: Commands, perceivers: Query<Entity, With<Perceiving>>) {
    for perceiver in &perceivers {
        commands.entity(perceiver).remove::<Perceiving>();
    }
}

/// Where an object looks from and which way: a character's eyes the way it faces
/// across the floor, anything else from where it is along its forward (-Z).
fn view_of(world: &World, of: Entity) -> (Vec3, Vec3) {
    let place = world_transform(world, of);
    match world.get::<Character>(of) {
        Some(character) => {
            let ahead = (place.rotation * Vec3::NEG_Z).with_y(0.0).try_normalize().unwrap_or(Vec3::NEG_Z);
            (place.translation + Vec3::Y * character.eye_height, ahead)
        }
        None => (place.translation, (place.rotation * Vec3::NEG_Z).try_normalize().unwrap_or(Vec3::NEG_Z)),
    }
}

/// The middle of what's seen: halfway up a character, or where it is.
fn middle_of(world: &World, of: Entity) -> Vec3 {
    let height = world.get::<Character>(of).map_or(0.0, |c| c.height * 0.5);
    world_transform(world, of).translation + Vec3::Y * height
}

/// Whether `looker`, with `sight`, sees `target` at `at` from `eyes` facing `ahead`;
/// `seeing` if it saw it last frame (then the losing distance counts).
fn sees(world: &mut World, looker: Entity, (eyes, ahead): (Vec3, Vec3), target: Entity, at: Vec3, sight: &SightSense, seeing: bool) -> bool {
    let way = at - eyes;
    let distance = way.length();
    let mut reach = if seeing { sight.lose_distance.max(sight.distance) } else { sight.distance };
    if !distance.is_finite() || distance > reach {
        return false;
    }
    if sight.angle < 180.0 && distance > 1e-3 && way.dot(ahead) / distance < sight.angle.to_radians().cos() {
        return false;
    }
    if sight.line_of_sight && !(ActorContext { ecs: world, entity: looker }.sight().has_line_from(eyes, target)) {
        return false;
    }
    if sight.needs_light > 0.0 && distance > sight.dark_distance {
        let lit = (super::light::brightness_at(world, at) / sight.needs_light).clamp(0.0, 1.0);
        let dark = sight.dark_distance.min(reach);
        reach = dark + (reach - dark) * lit;
        if distance > reach {
            return false;
        }
    }
    true
}

/// Each perceiver looks, forgets what it heard long enough ago, and its class is told
/// what it sensed and lost.
fn perceive(world: &mut World) {
    let dt = world.resource::<Time>().delta_secs();
    let mut perceivers = world.query_filtered::<Entity, With<Perceiving>>();
    let perceivers: Vec<Entity> = perceivers.iter(world).collect();
    let mut pawns = world.query_filtered::<Entity, With<Pawn>>();
    let pawns: Vec<Entity> = pawns.iter(world).collect();
    for perceiver in perceivers {
        // An earlier one's class may have removed it, or what it knows.
        let Some(mut now) = world.get::<Perceiving>(perceiver).cloned() else { continue };
        let mut told = Vec::new();
        for stimulus in &mut now.known {
            stimulus.age += dt;
        }
        if now.sight_on {
            let me = root_of(world, perceiver);
            let view = view_of(world, perceiver);
            // (One an earlier perceiver's class removed is left to "gone" below.)
            for &target in &pawns {
                if target == me || !is_there(world, target) {
                    continue;
                }
                let seeing = now.known(target, Sense::Sight).is_some_and(|s| s.sensed);
                let at = middle_of(world, target);
                if sees(world, perceiver, view, target, at, &now.sight, seeing) {
                    let seen = Stimulus { what: target, sense: Sense::Sight, sensed: true, at, strength: 1.0, age: 0.0, tag: String::new() };
                    if !seeing {
                        told.push(seen.clone());
                    }
                    now.note(seen);
                } else if seeing {
                    told.extend(lose(&mut now, target, Sense::Sight));
                }
            }
            // Gone, or no longer a pawn: lost where it was last seen.
            let gone: Vec<Entity> = now
                .known
                .iter()
                .filter(|s| s.sense == Sense::Sight && s.sensed && !(is_there(world, s.what) && pawns.contains(&s.what)))
                .map(|s| s.what)
                .collect();
            for what in gone {
                told.extend(lose(&mut now, what, Sense::Sight));
            }
        }
        if now.hearing_on {
            let forget_after = now.hearing.remember_for;
            let quiet: Vec<Entity> =
                now.known.iter().filter(|s| s.sense == Sense::Hearing && s.sensed && s.age >= forget_after).map(|s| s.what).collect();
            for what in quiet {
                told.extend(lose(&mut now, what, Sense::Hearing));
            }
        }
        // Only what perceiving changed: its settings as they are (its class may change
        // them as it's told).
        if let Some(mut kept) = world.get_mut::<Perceiving>(perceiver) {
            kept.known = now.known;
        }
        for stimulus in told {
            call_actor(world, perceiver, Call::PerceptionChanged(&stimulus));
        }
    }
}

/// `what` is no longer sensed by `sense`: what to tell.
fn lose(now: &mut Perceiving, what: Entity, sense: Sense) -> Option<Stimulus> {
    let known = now.known.iter_mut().find(|s| s.what == what && s.sense == sense)?;
    known.sensed = false;
    Some(known.clone())
}

/// `listener` heard `noise` (item 42's hearing): sensed by its hearing, if that's on.
pub(super) fn heard(world: &mut World, listener: Entity, noise: &Noise) {
    let what = root_of(world, noise.maker);
    let Some(mut now) = world.get_mut::<Perceiving>(listener) else { return };
    if !now.hearing_on {
        return;
    }
    let stimulus = Stimulus { what, sense: Sense::Hearing, sensed: true, at: noise.at, strength: noise.loudness, age: 0.0, tag: noise.tag.clone() };
    now.note(stimulus.clone());
    call_actor(world, listener, Call::PerceptionChanged(&stimulus));
}

impl PerceptionGroup<'_, '_> {
    fn me(&self) -> Entity {
        self.ctx.entity
    }

    /// Its [`Perceiving`], started from Properties > Perception if it hasn't yet.
    fn now(&mut self) -> Option<Mut<'_, Perceiving>> {
        let me = self.me();
        if !start(self.ctx.ecs, me) {
            return None;
        }
        self.ctx.ecs.get_mut::<Perceiving>(me)
    }

    /// What it senses now by `sense`, in the order it first sensed them. Unreal:
    /// `UAIPerceptionComponent::GetCurrentlyPerceivedActors`.
    pub fn perceived(mut self, sense: Sense) -> Vec<Entity> {
        self.now().map_or_else(Vec::new, |now| now.known.iter().filter(|s| s.sense == sense && s.sensed).map(|s| s.what).collect())
    }

    /// What it last knew of `what` by `sense`: sensed now or lost, where, how long
    /// ago; `None` if it never sensed it (or forgot). Unreal:
    /// `UAIPerceptionComponent::GetActorsPerception` (its last sensed stimuli).
    pub fn stimulus_of(mut self, what: Entity, sense: Sense) -> Option<Stimulus> {
        self.now()?.known(what, sense).cloned()
    }

    /// Turns one of its senses on or off, until play stops (Properties > Perception
    /// says how it starts). Off, it forgets what it sensed by it without being told;
    /// hearing turned on listens with the range and share through walls it had
    /// (`set_hearing`), and turned off keeps them for then (its hearing, and
    /// `on_noise_heard`, go on as they are). False if it's gone. Unreal:
    /// `UAIPerceptionComponent::SetSenseEnabled`.
    pub fn set_sense_enabled(mut self, sense: Sense, on: bool) -> bool {
        let me = self.me();
        let Some(now) = self.now() else { return false };
        let was = match sense {
            Sense::Sight => now.sight_on,
            Sense::Hearing => now.hearing_on,
        };
        let listening = self.ctx.ecs.get::<Hearing>(me).copied();
        let Some(mut now) = self.ctx.ecs.get_mut::<Perceiving>(me) else { return false };
        match sense {
            Sense::Sight => now.sight_on = on,
            Sense::Hearing => now.hearing_on = on,
        }
        if !on {
            now.known.retain(|s| s.sense != sense);
        }
        if sense == Sense::Hearing && was != on {
            if on {
                let hearing = now.hearing;
                self.ctx.ecs.entity_mut(me).insert(Hearing { range: hearing.range, through_walls: hearing.through_walls });
            } else if let Some(listening) = listening {
                now.hearing.range = listening.range;
                now.hearing.through_walls = listening.through_walls;
            }
        }
        true
    }

    /// Whether one of its senses is on. Unreal: `UAIPerceptionComponent::IsSenseEnabled`.
    pub fn is_sense_enabled(mut self, sense: Sense) -> bool {
        self.now().is_some_and(|now| match sense {
            Sense::Sight => now.sight_on,
            Sense::Hearing => now.hearing_on,
        })
    }

    /// Sets how it sees (numbers out of range are brought in), until play stops;
    /// whether it sees at all is `set_sense_enabled`. False if it's gone. Unreal:
    /// `UAIPerceptionComponent::ConfigureSense` with a `UAISenseConfig_Sight`.
    pub fn set_sight(mut self, sight: SightSense) -> bool {
        let Some(mut now) = self.now() else { return false };
        now.sight = sight.clamped();
        true
    }

    /// How it sees (Properties > Perception > Sight, or the defaults if it has none).
    pub fn sight(mut self) -> SightSense {
        self.now().map_or_else(SightSense::default, |now| now.sight)
    }

    /// Sets how it hears, until play stops: the range and the share through walls go
    /// into its hearing (`hearing.set_range`, `set_through_walls`) while the sense is
    /// on. False if it's gone. Unreal: `ConfigureSense` with a `UAISenseConfig_Hearing`.
    pub fn set_hearing(mut self, hearing: HearingSense) -> bool {
        let me = self.me();
        let hearing = hearing.clamped();
        let Some(mut now) = self.now() else { return false };
        now.hearing = hearing;
        if now.hearing_on {
            self.ctx.ecs.entity_mut(me).insert(Hearing { range: hearing.range, through_walls: hearing.through_walls });
        }
        true
    }

    /// How it hears: its hearing's range and share through walls while the sense is
    /// on (`hearing.range` says the same), and how long it remembers a noise.
    pub fn hearing(mut self) -> HearingSense {
        let me = self.me();
        let Some(now) = self.now() else { return HearingSense::default() };
        let (on, mut hearing) = (now.hearing_on, now.hearing);
        if let Some(listening) = self.ctx.ecs.get::<Hearing>(me).filter(|_| on) {
            hearing.range = listening.range;
            hearing.through_walls = listening.through_walls;
        }
        hearing
    }

    /// Forgets all it sensed, without being told: what it still sees is seen again
    /// (and told) next time it looks. Unreal: `UAIPerceptionComponent::ForgetAll`.
    pub fn forget_all(mut self) {
        if let Some(mut now) = self.now() {
            now.known.clear();
        }
    }
}

#[cfg(test)]
#[path = "perception_tests.rs"]
mod tests;
