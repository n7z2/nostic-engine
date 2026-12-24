//! Noises game code makes, with a place and a loudness, and the objects that hear
//! them: like Unreal's `AActor::MakeNoise` and `UAISense_Hearing::ReportNoiseEvent`
//! for making one, and a `UPawnSensingComponent`'s hearing (its `HearingThreshold`
//! and `LOSHearingThreshold`, its `OnHearNoise`) for hearing it (rule 14).
//!
//! - A noise isn't a sound: nothing is heard by the player. Game code makes one where
//!   something sounds (a door, a step, a thrown bottle), often next to playing it.
//! - An object listens once it has a hearing range ([`HearingGroup::set_range`]). It
//!   hears a noise within its range times the noise's loudness (and within the
//!   noise's own largest range, if it has one); with something solid between, only
//!   within its [`Hearing::through_walls`] share of that. Its class is told
//!   ([`Actor::on_noise_heard`](super::Actor::on_noise_heard)), once per noise, never
//!   for its own: a component's noises are its object's, and a component listening
//!   hears as its object (its object's model doesn't stop what it hears).
//! - Told while playing, after the frame's movement, so in the frame it was made;
//!   while the game is paused, noises wait. Ranges set from code last until play stops.
//! - None of it knows about a mechanic: a monster that listens is game code built
//!   from it (rule 13). Perception's hearing (Properties > Perception) is this: its
//!   range goes into [`Hearing`], and what's heard is told to it too.
//!
//! Guide: `docs/manual/ActorContext.md`, "hearing" (for now `docs/DOCS_TODO.md`).

use bevy::{ecs::entity_disabling::Disabled, prelude::*};

use super::{attach::carried_by, call_actor, group::HearingGroup, looking::{self, root_of}, world_transform, Call, PlaySet, StopSet};
use crate::{character::Character, collision::SIGHT_LAYER, EngineMode};

pub(super) fn build(app: &mut App) {
    app.init_resource::<Noises>()
        .add_systems(Update, tell_noises.in_set(PlaySet::Hits))
        .add_systems(OnEnter(EngineMode::Playing), forget_noises)
        .add_systems(OnExit(EngineMode::Playing), (forget_noises, forget_hearing).in_set(StopSet::Cleanup));
}

/// A noise as a listener hears it, in [`Actor::on_noise_heard`](super::Actor::on_noise_heard).
/// Unreal: `OnHearNoise`'s instigator, location and volume, an `FAIStimulus`'s tag.
#[derive(Clone, Debug, PartialEq)]
pub struct Noise {
    /// Where it was made.
    pub at: Vec3,
    /// How loud it was made: 1 is heard as far as a listener's range, 2 twice as far.
    pub loudness: f32,
    /// Who made it: the actor that made it, or the object it was made for
    /// ([`HearingGroup::emit_by`]). It may be gone by now.
    pub maker: Entity,
    /// What kind of noise, in the game's own words ("steps", "door"); may be empty.
    pub tag: String,
}

/// How an object hears noises, set from code ([`HearingGroup::set_range`],
/// [`HearingGroup::set_through_walls`]) until play stops. Unreal: a
/// `UPawnSensingComponent`'s hearing thresholds, AI Perception's hearing range.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct Hearing {
    /// Metres within which a noise of loudness 1 is heard with nothing solid
    /// between; 0 hears nothing.
    pub range: f32,
    /// How much of that is left with something solid between: 0 hears nothing
    /// through walls, 1 walls make no difference.
    pub through_walls: f32,
}

impl Default for Hearing {
    /// Deaf, but walls making no difference once it has a range (as Unreal's AI hearing).
    fn default() -> Self {
        Self { range: 0.0, through_walls: 1.0 }
    }
}

impl Hearing {
    /// Whether ears at `ears` hear `noise`, made no further than `max_range` away
    /// (0: no limit of its own); `clear` says, when asked, whether nothing solid
    /// is between the two.
    pub(crate) fn hears(&self, ears: Vec3, noise: &Noise, max_range: f32, clear: impl FnOnce() -> bool) -> bool {
        let distance = ears.distance(noise.at);
        let reach = self.range.max(0.0) * noise.loudness.max(0.0);
        if !(reach > 0.0) || distance > reach || (max_range > 0.0 && distance > max_range) || !distance.is_finite() {
            return false;
        }
        let through = self.through_walls.clamp(0.0, 1.0);
        distance <= reach * through || clear()
    }
}

/// Metres round a noise that don't stop it: what it was made on or against.
const NEAR_THE_NOISE: f32 = 0.25;

/// A noise made since they were last told, with how far it may carry at most.
struct Made {
    noise: Noise,
    max_range: f32,
}

/// The noises made and not yet told.
#[derive(Resource, Default)]
struct Noises(Vec<Made>);

fn forget_noises(mut noises: ResMut<Noises>) {
    noises.0.clear();
}

/// Ranges set from code last until play stops.
fn forget_hearing(mut commands: Commands, listeners: Query<Entity, With<Hearing>>) {
    for listener in &listeners {
        commands.entity(listener).remove::<Hearing>();
    }
}

/// Where an object hears from: a character's eyes, or where it is.
fn ears_of(world: &World, of: Entity) -> Vec3 {
    let height = world.get::<Character>(of).map_or(0.0, |c| c.eye_height);
    world_transform(world, of).translation + Vec3::Y * height
}

/// Tells each listener the noises it hears, in the order they were made.
pub(super) fn tell_noises(world: &mut World) {
    let made = std::mem::take(&mut world.resource_mut::<Noises>().0);
    if made.is_empty() {
        return;
    }
    let mut listeners = world.query::<(Entity, &Hearing)>();
    let listeners: Vec<(Entity, Hearing)> = listeners.iter(world).filter(|(_, h)| h.range > 0.0).map(|(e, h)| (e, *h)).collect();
    if listeners.is_empty() {
        return;
    }
    // Bodies don't stop a noise, walls and closed doors do (what blocks Sight, as
    // the sounds the player hears are muffled by).
    let mut characters = world.query_filtered::<Entity, With<Character>>();
    let characters: Vec<Entity> = characters.iter(world).collect();
    let gone = |world: &World, e: Entity| world.get_entity(e).map_or(true, |e| e.contains::<Disabled>());
    for Made { noise, max_range } in made {
        // A component's noise is its object's (Unreal: the owner of whatever made it),
        // and its object's own model doesn't stop it.
        let maker = root_of(world, noise.maker);
        let mut left_out = characters.clone();
        left_out.push(maker);
        if !gone(world, maker) {
            left_out.extend(carried_by(world, maker));
        }
        for &(listener, hearing) in &listeners {
            // Its own, or its object's (a component listening hears as its object);
            // an earlier one's class may have removed it, or changed how it hears.
            let object = root_of(world, listener);
            if object == maker || gone(world, listener) {
                continue;
            }
            let hearing = world.get::<Hearing>(listener).copied().unwrap_or(hearing);
            let ears = ears_of(world, listener);
            let clear = || {
                // Not its object, nor what that carries, which its ears may be inside.
                let mut left_out = left_out.clone();
                left_out.push(object);
                left_out.extend(carried_by(world, object));
                // From the ears, and not quite to the noise: one made on a floor,
                // a wall or the thing it hit isn't behind that.
                let way = noise.at - ears;
                let reach = way.length() - NEAR_THE_NOISE;
                reach <= 0.0 || looking::cast(world, ears, way, reach, &left_out, SIGHT_LAYER).is_none()
            };
            if hearing.hears(ears, &noise, max_range, clear) {
                call_actor(world, listener, Call::NoiseHeard(&noise));
                super::perception::heard(world, listener, &noise);
            }
        }
    }
}

/// Whether `of` is there to be changed: not gone, nor removed until play stops.
fn there(world: &World, of: Entity) -> bool {
    world.get_entity(of).is_ok_and(|e| !e.contains::<Disabled>())
}

impl HearingGroup<'_, '_> {
    /// Makes a noise at `at`, made by this actor, for the objects that listen
    /// ([`set_range`](Self::set_range)): heard within a listener's range times
    /// `loudness` (1 as far as its range, 2 twice as far; 0 or less, by none) and,
    /// if `max_range` is more than 0, no further than that from `at`. `tag` says
    /// what kind of noise it is, in the game's own words ("steps"); may be empty.
    /// Told after this frame's movement, waiting while the game is paused. Not a
    /// sound: play one too for the player to hear it. Unreal: `AActor::MakeNoise`.
    pub fn emit(self, at: Vec3, loudness: f32, max_range: f32, tag: &str) {
        let me = self.ctx.entity;
        self.emit_by(me, at, loudness, max_range, tag);
    }

    /// The same, made by another object (`maker`, who listeners are told made it,
    /// and who doesn't hear it itself), such as the player whose steps this actor
    /// tells. Unreal: `UAISense_Hearing::ReportNoiseEvent` with its Instigator.
    pub fn emit_by(self, maker: Entity, at: Vec3, loudness: f32, max_range: f32, tag: &str) {
        if !at.is_finite() || !(loudness > 0.0) || !loudness.is_finite() {
            return;
        }
        let noise = Noise { at, loudness, maker, tag: tag.trim().to_owned() };
        let max_range = if max_range.is_finite() { max_range.max(0.0) } else { 0.0 };
        self.ctx.ecs.resource_mut::<Noises>().0.push(Made { noise, max_range });
    }

    /// Has `of` (an object or a component with a class) listen: it hears a noise
    /// of loudness 1 within `range` metres with nothing solid between, and its class
    /// is told ([`Actor::on_noise_heard`](super::Actor::on_noise_heard)); 0 or less
    /// and it hears nothing. Until play stops. False if `of` is gone. Unreal: a
    /// `UPawnSensingComponent`'s `LOSHearingThreshold`, AI Perception's hearing range.
    pub fn set_range(self, of: Entity, range: f32) -> bool {
        if !there(self.ctx.ecs, of) {
            return false;
        }
        let range = if range.is_finite() { range.max(0.0) } else { 0.0 };
        let mut entity = self.ctx.ecs.entity_mut(of);
        match entity.get_mut::<Hearing>() {
            Some(mut hearing) => hearing.range = range,
            None => {
                entity.insert(Hearing { range, ..default() });
            }
        }
        true
    }

    /// How far `of` hears a noise of loudness 1, in metres; 0 if it doesn't listen
    /// or is gone.
    pub fn range(self, of: Entity) -> f32 {
        if !there(self.ctx.ecs, of) {
            return 0.0;
        }
        self.ctx.get::<Hearing>(of).map_or(0.0, |h| h.range)
    }

    /// How much of its range `of` still hears with something solid between (a wall,
    /// a closed door), 0 to 1: 0 nothing through walls, 1 (as it starts) walls make
    /// no difference. Until play stops. False if `of` is gone. Unreal: a
    /// `UPawnSensingComponent`'s `HearingThreshold` (the range without a line of
    /// sight) against its `LOSHearingThreshold`.
    pub fn set_through_walls(self, of: Entity, amount: f32) -> bool {
        if !there(self.ctx.ecs, of) {
            return false;
        }
        let amount = if amount.is_finite() { amount.clamp(0.0, 1.0) } else { 1.0 };
        let mut entity = self.ctx.ecs.entity_mut(of);
        match entity.get_mut::<Hearing>() {
            Some(mut hearing) => hearing.through_walls = amount,
            None => {
                entity.insert(Hearing { through_walls: amount, ..default() });
            }
        }
        true
    }

    /// How much of its range `of` hears through walls, 0 to 1; 1 if it was never
    /// set or `of` is gone.
    pub fn through_walls(self, of: Entity) -> f32 {
        if !there(self.ctx.ecs, of) {
            return 1.0;
        }
        self.ctx.get::<Hearing>(of).map_or(1.0, |h| h.through_walls)
    }
}

#[cfg(test)]
#[path = "hearing_tests.rs"]
mod tests;
