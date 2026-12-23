//! Events in a model's clips: names put on moments of them in the editor and kept with
//! the model's import settings ([`ClipEvent`]), told to the class of the object as its
//! clip plays past them. (Unreal: Anim Notifies.)
//!
//! - **Through `on_event(name, from)`**, like any other event, so a class, and a routine
//!   that waits for one, hears them with nothing new to learn. `from` is the object whose
//!   clip it is: itself for a class's own model, which no other object sends as.
//! - **To whom:** the object with the model if it has a class, else the nearest object it's
//!   a part of that has one: a character whose body is an object under it, a prefab put
//!   together from several. Not to what it was only attached to in play, which carries it.
//! - **Once for each time it's passed,** at any speed and backwards, in the order they're
//!   passed, however much of the clip one frame plays. One at the start is told as the clip
//!   starts and at each loop's start, one at the very end at each end. In the game's pause
//!   and while the editor holds it the clip stands still, and so do its events.
//! - **Not told:** what a stop or another clip cuts off, and what's jumped over when code
//!   puts the clip somewhere else.
//! - **While one clip fades into another** only the one that comes in tells its events, so
//!   two walks don't both put a foot down. (Unreal's clips tell theirs down to a weight of
//!   nearly 0, unless set otherwise.)
//! - **A sequence** moves objects and bones itself and plays no clip, so it tells none; nor
//!   does a clip played by a tool ([`ClipPlay`](super::ClipPlay)), nor one in a widget or
//!   anything else that isn't an object of the level ([`Effect`]).
//! - **Several clips at once** without one fading into another (code that plays them on
//!   the player itself): theirs in the order they're come to in the frame.
//!
//! They arrive with the next frame's events, as those game code sends do.

use std::time::Duration;

use bevy::{animation::{advance_animations, RepeatAnimation}, prelude::*};

use super::{states::StatesPlay, AnimatedModel, AnimationLibrary};
use crate::{
    actor::{ActorData, ActorEvents, Attached},
    import::{ClipEvent, ModelImports},
    shadows::Effect,
    EngineMode,
};

pub(super) fn build(app: &mut App) {
    app.add_systems(OnEnter(EngineMode::Playing), start_clips_again)
        // As they're about to go on by this frame's time.
        .add_systems(PostUpdate, tell_events.before(advance_animations).run_if(in_state(EngineMode::Playing)));
}

/// The most times one frame goes round a clip: a very short one at a very high speed.
const MOST_ROUNDS: u32 = 100;

/// What a clip goes through in one frame.
#[derive(Clone, Copy, Debug)]
struct Passing {
    from: f32,
    /// Seconds of the clip, less than 0 backwards.
    by: f32,
    length: f32,
    /// It starts now, so `from` itself wasn't there before.
    starts: bool,
    /// How many more times it goes through, if not for ever.
    rounds: Option<u32>,
}

impl Passing {
    /// The pieces of the clip gone through, each from where to where and whether where it's
    /// from counts: where it's to always does. As Bevy goes on with a clip
    /// (`ActiveAnimation::update`).
    fn pieces(self) -> Vec<(f32, f32, bool)> {
        let Self { from, by, length, starts, rounds } = self;
        if !(length > 0.0 && from.is_finite() && by.is_finite()) {
            // Only a moment long.
            return if starts { vec![(0.0, 0.0, true)] } else { Vec::new() };
        }
        let most = rounds.unwrap_or(MOST_ROUNDS).min(MOST_ROUNDS);
        // (Bevy leaves it before its start after more than a whole round backwards.)
        let from = if rounds.is_none() && from < 0.0 { from.rem_euclid(length) } else { from };
        let backwards = by < 0.0;
        let (end, begin) = if backwards { (0.0, length) } else { (length, 0.0) };
        let (mut at, mut counts, mut to) = (from, starts, from + by);
        let mut pieces = Vec::new();
        for _ in 0..most {
            // Forwards its end is its start again, backwards its start is still its start.
            if if backwards { to >= 0.0 } else { to < length } {
                pieces.push((at, to, counts));
                break;
            }
            pieces.push((at, end, counts));
            (at, counts) = (begin, true);
            to += if backwards { length } else { -length };
        }
        pieces
    }

    /// Those of `events` (of this clip) it passes, in that order, each with how far into
    /// this frame's piece of the clip it is (seconds of the clip); of several at one moment
    /// the first in the list first.
    fn passes<'a>(self, events: &[&'a ClipEvent]) -> Vec<(f32, &'a ClipEvent)> {
        let mut timed: Vec<(f32, &ClipEvent)> = events.iter().filter_map(|event| Some((event.moment(self.length)?, *event))).collect();
        timed.sort_by(|(a, _), (b, _)| if self.by < 0.0 { b.total_cmp(a) } else { a.total_cmp(b) });
        let (mut passed, mut gone) = (Vec::new(), 0.0);
        for (from, to, counts) in self.pieces() {
            let is_in = |at: f32| match self.by < 0.0 {
                true => (at < from || counts && at == from) && at >= to,
                false => (at > from || counts && at == from) && at <= to,
            };
            passed.extend(timed.iter().filter(|(at, _)| is_in(*at)).map(|(at, event)| (gone + (at - from).abs(), *event)));
            gone += (to - from).abs();
        }
        passed
    }
}

pub(super) fn tell_events(
    time: Res<Time>,
    imports: Option<Res<ModelImports>>,
    told: Option<ResMut<ActorEvents>>,
    clips: Res<Assets<AnimationClip>>,
    // (A widget's or a tool's model isn't the level's.)
    models: Query<(Entity, &AnimatedModel, &AnimationLibrary, Option<&StatesPlay>), Without<Effect>>,
    players: Query<(&AnimationPlayer, Option<&AnimationTransitions>)>,
    classes: Query<(), With<ActorData>>,
    above: Query<&ChildOf>,
    attached: Query<(), With<Attached>>,
) {
    let (Some(imports), Some(mut told), seconds) = (imports, told, time.delta_secs()) else { return };
    if seconds <= 0.0 {
        return; // paused: what starts now starts as it goes on
    }
    for (object, model, library, states) in &models {
        let Some(events) = model.gltf.path().map(|path| imports.events_at(path)).filter(|events| !events.is_empty()) else { continue };
        let Some((player, transitions)) = library.player.and_then(|player| players.get(player).ok()) else { continue };
        let Some(listener) = listener(object, &classes, &above, &attached) else { continue };
        // The one that came in last, not those that fade out; with clips started past the
        // transitions, each.
        let comes_in = transitions.and_then(AnimationTransitions::get_main_animation).filter(|node| player.is_playing_animation(*node));
        // Animation states: the clip that weighs most in the state it's in.
        let playing: Vec<(&str, AnimationNodeIndex, &Handle<AnimationClip>)> = match states {
            Some(states) => states
                .leading
                .as_ref()
                .and_then(|(name, node)| Some((name.as_str(), *node, &library.clips.get(name)?.clip)))
                .into_iter()
                .collect(),
            None => library
                .clips
                .iter()
                .filter(|(_, entry)| comes_in.is_none_or(|node| node == entry.node))
                .map(|(name, entry)| (name.as_str(), entry.node, &entry.clip))
                .collect(),
        };
        // Of clips that play together, in the order they're come to this frame.
        let mut passed: Vec<(f32, &str)> = Vec::new();
        for (name, node, clip) in playing {
            let Some(active) = player.animation(node).filter(|active| !active.is_paused() && !active.is_finished()) else { continue };
            let Some(clip) = clips.get(clip) else { continue };
            let passing = Passing {
                from: active.seek_time(),
                by: seconds * active.speed(),
                length: clip.duration(),
                starts: active.elapsed() == 0.0,
                rounds: match active.repeat_mode() {
                    RepeatAnimation::Never => Some(1),
                    RepeatAnimation::Count(count) => Some(count.saturating_sub(active.completions())),
                    RepeatAnimation::Forever => None,
                },
            };
            let of_clip: Vec<&ClipEvent> = events.iter().filter(|event| event.clip == *name).collect();
            let speed = active.speed().abs().max(f32::EPSILON);
            passed.extend(passing.passes(&of_clip).into_iter().map(|(gone, event)| (gone / speed, event.name.as_str())));
        }
        // (Stable: those of one clip at one moment stay in their order.)
        passed.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (_, name) in passed {
            told.send(listener, object, name);
        }
    }
}

/// Who's told of the events in the clips of `object`'s model: itself, or the nearest it's a
/// part of, with a class.
fn listener(object: Entity, classes: &Query<(), With<ActorData>>, above: &Query<&ChildOf>, attached: &Query<(), With<Attached>>) -> Option<Entity> {
    let mut at = object;
    while !classes.contains(at) {
        if attached.contains(at) {
            return None; // carried, not a part of it
        }
        at = above.get(at).ok()?.parent();
    }
    Some(at)
}

/// The models of the level play their clips while it's edited too. As play starts each is
/// at the start of the one it starts with, as in a game on its own, whose models come with
/// the level. One that was stopped (to pose it on the Timeline) stays so.
fn start_clips_again(models: Query<(&AnimatedModel, &AnimationLibrary), Without<StatesPlay>>, mut players: Query<(&mut AnimationPlayer, &mut AnimationTransitions)>) {
    for (model, library) in &models {
        let Some((mut player, mut transitions)) = library.player.and_then(|player| players.get_mut(player).ok()) else { continue };
        if player.playing_animations().next().is_none() {
            continue;
        }
        if let Some(entry) = library.starts_with(model) {
            player.stop_all();
            *transitions = AnimationTransitions::new();
            transitions.play(&mut player, entry.node, Duration::ZERO).repeat();
        }
    }
}

#[cfg(test)]
#[path = "events_tests.rs"]
mod tests;
