//! Keyframe sequencer data model.
//!
//! A [`Sequence`] has [`TransformTrack`]s (object moves), and keys of camera cuts,
//! clips, sounds, subtitle lines and events; game code plays it
//! (`actor::sequences`, `sequences.play`). A transform track targets either a
//! named object in the level (`target = ["Door"]`) or a bone of a skinned
//! model (`target = ["Armature", "Hips", "Spine"]`, plus the exact glTF
//! `AnimationTargetId` in `target_id`).
//!
//! Sequences are plain data: files of `assets/` ending in [`SEQUENCE_EXTENSION`]
//! (anywhere, as Unreal's Level Sequences in the Content Browser; older ones are
//! plain `.ron`), made and edited in the editor's Timeline tab, previewed there by
//! [`drive_active_sequence`] (moves, and models posed in their clips) and [`cut_view`]
//! (the view through its camera cut), placed in a level as a Sequence Player
//! ([`PlacedSequence`]), and converted to a Bevy `AnimationClip` with
//! [`Sequence::to_animation_clip`] for gameplay use.
//!
//! Values are stored as plain arrays so the file format doesn't depend on
//! Bevy's serde features.

use std::{collections::HashMap, path::Path, time::Duration};

use bevy::{
    animation::{animated_field, animation_curves::AnimatableCurve, AnimationTarget, AnimationTargetId, RepeatAnimation},
    math::curve::UnevenSampleAutoCurve,
    prelude::*,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub use crate::actor::see_through::CameraView;
use super::{states, AnimationLibrary, GoingOn};
use crate::{actor::EventCall, level::LevelObject, widget::Ease};

/// The ending of a sequence's file: `Intro.sequence.ron`. Unreal: a Level Sequence asset.
pub const SEQUENCE_EXTENSION: &str = "sequence.ron";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Interp {
    #[default]
    Linear,
    /// Hold value until the next key.
    Step,
    // TODO: Bezier with tangents, like UE's curve editor.
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TransformKey {
    pub time: f32,
    pub translation: [f32; 3],
    pub rotation: [f32; 4],
    pub scale: [f32; 3],
    #[serde(default)]
    pub interp: Interp,
}

impl TransformKey {
    pub fn from_transform(time: f32, t: &Transform, interp: Interp) -> Self {
        Self {
            time,
            translation: t.translation.to_array(),
            rotation: t.rotation.to_array(),
            scale: t.scale.to_array(),
            interp,
        }
    }

    pub fn translation(&self) -> Vec3 {
        Vec3::from_array(self.translation)
    }
    pub fn rotation(&self) -> Quat {
        Quat::from_array(self.rotation).normalize()
    }
    pub fn scale(&self) -> Vec3 {
        Vec3::from_array(self.scale)
    }
    pub fn to_transform(&self) -> Transform {
        Transform {
            translation: self.translation(),
            rotation: self.rotation(),
            scale: self.scale(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TransformTrack {
    /// Name path from the animation root (or a single object name).
    pub target: Vec<String>,
    /// Exact glTF animation target id (bones), if known.
    #[serde(default)]
    pub target_id: Option<u128>,
    pub keys: Vec<TransformKey>,
}

impl TransformTrack {
    pub fn label(&self) -> String {
        self.target.last().cloned().unwrap_or_else(|| "<unnamed>".into())
    }

    /// Insert or replace the key at `key.time`, keeping keys sorted.
    pub fn set_key(&mut self, key: TransformKey) {
        const EPS: f32 = 1.0 / 240.0;
        if let Some(existing) = self.keys.iter_mut().find(|k| (k.time - key.time).abs() < EPS) {
            *existing = key;
        } else {
            self.keys.push(key);
            self.keys.sort_by(|a, b| a.time.total_cmp(&b.time));
        }
    }

    pub fn remove_key_near(&mut self, time: f32, tolerance: f32) {
        self.keys.retain(|k| (k.time - time).abs() > tolerance);
    }

    pub fn sample(&self, time: f32) -> Option<Transform> {
        let first = self.keys.first()?;
        if time <= first.time || self.keys.len() == 1 {
            return Some(first.to_transform());
        }
        let last = self.keys.last()?;
        if time >= last.time {
            return Some(last.to_transform());
        }
        let i = self.keys.partition_point(|k| k.time <= time) - 1;
        let (a, b) = (&self.keys[i], &self.keys[i + 1]);
        if a.interp == Interp::Step {
            return Some(a.to_transform());
        }
        let s = ((time - a.time) / (b.time - a.time).max(1e-6)).clamp(0.0, 1.0);
        Some(Transform {
            translation: a.translation().lerp(b.translation(), s),
            rotation: a.rotation().slerp(b.rotation(), s),
            scale: a.scale().lerp(b.scale(), s),
        })
    }
}

/// A cut to another view: from `time`, the player sees through the object named
/// `camera` (a placed Camera, with its field of view and aspect ratio; any other
/// object as it faces, with the player's field of view), blending from the view
/// before over `blend` seconds (0: a cut). Unreal: a section of the Camera Cut
/// track, its blend-in.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CameraCut {
    pub time: f32,
    pub camera: String,
    #[serde(skip_serializing_if = "is_zero")]
    pub blend: f32,
}

/// A clip of the model of the object named `object` (its own, or its first model
/// component) played from `time`, blending in from what it played over `blend`
/// seconds; held at its end, or round again with `looping`. A model playing
/// animation states doesn't take it (said in the log). Unreal: a section of a
/// Skeletal Animation track.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AnimationKey {
    pub time: f32,
    pub object: String,
    pub clip: String,
    #[serde(skip_serializing_if = "is_false")]
    pub looping: bool,
    #[serde(skip_serializing_if = "is_zero")]
    pub blend: f32,
}

/// A sound (a file of `assets/`, or a folder to pick from) played from `time`,
/// on the object named `object` and following it, or heard everywhere for "".
/// With `volume` times its own, in the sound group `group` (by its name in
/// Project Settings > Sound; "" the Default Group). A sound with subtitle lines
/// (its import settings) tells them as it plays: a voice line. Unreal: a section
/// of an Audio track (a master one, or on a binding for "attached").
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SoundKey {
    pub time: f32,
    pub sound: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub object: String,
    pub volume: f32,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub group: String,
}

impl Default for SoundKey {
    fn default() -> Self {
        Self { time: 0.0, sound: String::new(), object: String::new(), volume: 1.0, group: String::new() }
    }
}

/// A line of text told to the game from `time`, for `seconds`, as a sound's
/// subtitle lines are (every class's `on_subtitle`): words on screen with no
/// sound of their own. Unreal has no such track (subtitles come from sounds); a
/// game would use an Event track.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SubtitleKey {
    pub time: f32,
    pub text: String,
    pub seconds: f32,
}

/// The event `event` sent to the object named `object` as play passes `time`,
/// as `events.send` sends one (its class's `on_event`, or what the engine does
/// for `show`, `hide`, `play`... on any object), from the sequence's player. Not
/// told when play jumps over it. Unreal: a trigger of an Event track.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EventKey {
    pub time: f32,
    pub object: String,
    pub event: String,
}

fn is_zero(n: &f32) -> bool {
    *n == 0.0
}

fn is_false(b: &bool) -> bool {
    !*b
}

/// A sequence of keys on tracks, played from game code (`sequences.play`): what
/// moves where (`tracks`), the camera cuts, the clips models play, sounds,
/// subtitle lines and events, each at its time. Unreal: a Level Sequence.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Sequence {
    pub name: String,
    pub length: f32,
    pub fps: f32,
    /// Object moves: where named objects (or bones) are at each key.
    pub tracks: Vec<TransformTrack>,
    /// The views it cuts to, by time.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub camera_cuts: Vec<CameraCut>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub animations: Vec<AnimationKey>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sounds: Vec<SoundKey>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub subtitles: Vec<SubtitleKey>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub events: Vec<EventKey>,
    /// Seconds the view takes to blend back to the player's own once it ends
    /// (with a camera cut in it; 0: a cut). Unreal: the last Camera Cut section's
    /// blend-out (`EaseOut` with Can Blend).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub blend_out: f32,
}

impl Default for Sequence {
    fn default() -> Self {
        Self {
            name: "NewSequence".into(),
            length: 5.0,
            fps: 30.0,
            tracks: Vec::new(),
            camera_cuts: Vec::new(),
            animations: Vec::new(),
            sounds: Vec::new(),
            subtitles: Vec::new(),
            events: Vec::new(),
            blend_out: 0.0,
        }
    }
}

impl Sequence {
    /// Key an object or bone by name at `time`.
    pub fn key_transform(&mut self, name: &str, time: f32, transform: &Transform) {
        let key = TransformKey::from_transform(time, transform, Interp::Linear);
        if let Some(track) = self
            .tracks
            .iter_mut()
            .find(|t| t.target.last().map(String::as_str) == Some(name))
        {
            track.set_key(key);
        } else {
            self.tracks.push(TransformTrack {
                target: vec![name.to_owned()],
                target_id: None,
                keys: vec![key],
            });
        }
    }

    /// The camera cut in effect at `time`: the last at or before it; none before the first.
    pub fn camera_cut_at(&self, time: f32) -> Option<&CameraCut> {
        self.camera_cuts.iter().filter(|cut| cut.time <= time).max_by(|a, b| a.time.total_cmp(&b.time))
    }

    /// Each object's clip in effect at `time`: of each object, its last key at or before it.
    pub fn animations_at(&self, time: f32) -> Vec<&AnimationKey> {
        let mut at: Vec<&AnimationKey> = Vec::new();
        for key in self.animations.iter().filter(|key| key.time <= time) {
            match at.iter_mut().find(|k| k.object == key.object) {
                Some(k) if k.time <= key.time => *k = key,
                Some(_) => {}
                None => at.push(key),
            }
        }
        at
    }

    /// The subtitle line shown at `time`, if any, with the seconds of it left: the
    /// last that started at or before it and hasn't ended.
    pub fn subtitle_at(&self, time: f32) -> Option<(&SubtitleKey, f32)> {
        let key = self.subtitles.iter().filter(|key| key.time <= time).max_by(|a, b| a.time.total_cmp(&b.time))?;
        let left = key.time + key.seconds - time;
        (left > 0.0).then_some((key, left))
    }

    /// Reads a sequence's text, as its file holds it.
    pub fn from_text(text: &str) -> Result<Self, String> {
        ron::from_str(text).map_err(|e| e.to_string())
    }

    pub fn save_ron(&self, path: &Path) -> Result<(), String> {
        let text = ron::ser::to_string_pretty(self, ron::ser::PrettyConfig::default())
            .map_err(|e| e.to_string())?;
        crate::level::write_safely(path, &text)
    }

    pub fn load_ron(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
        Self::from_text(&text)
    }

    /// Convert to a Bevy `AnimationClip` (linear interpolation; Step keys are
    /// approximated). Bone tracks use their stored glTF target id; object
    /// tracks use `AnimationTargetId::from_names(target)` – give the object an
    /// `AnimationTarget` with that id to play it with an `AnimationPlayer`.
    pub fn to_animation_clip(&self) -> AnimationClip {
        let mut clip = AnimationClip::default();
        for track in &self.tracks {
            if track.keys.is_empty() {
                continue;
            }
            let id = match track.target_id {
                Some(raw) => AnimationTargetId(Uuid::from_u128(raw)),
                None => {
                    let names: Vec<Name> = track.target.iter().map(|s| Name::new(s.clone())).collect();
                    AnimationTargetId::from_names(names.iter())
                }
            };

            // Curves need at least two samples.
            let mut keys = track.keys.clone();
            if keys.len() == 1 {
                let mut k = keys[0].clone();
                k.time = (k.time + 1.0 / self.fps.max(1.0)).max(self.length);
                keys.push(k);
            }

            if let Ok(curve) =
                UnevenSampleAutoCurve::new(keys.iter().map(|k| (k.time, k.translation())))
            {
                clip.add_curve_to_target(
                    id,
                    AnimatableCurve::new(animated_field!(Transform::translation), curve),
                );
            }
            if let Ok(curve) = UnevenSampleAutoCurve::new(keys.iter().map(|k| (k.time, k.rotation())))
            {
                clip.add_curve_to_target(
                    id,
                    AnimatableCurve::new(animated_field!(Transform::rotation), curve),
                );
            }
            if let Ok(curve) = UnevenSampleAutoCurve::new(keys.iter().map(|k| (k.time, k.scale()))) {
                clip.add_curve_to_target(
                    id,
                    AnimatableCurve::new(animated_field!(Transform::scale), curve),
                );
            }
        }
        clip
    }
}

/// A placed object that plays a sequence (Properties > Sequence Player; Unreal: a Level
/// Sequence Actor with its Level Sequence, Auto Play and Loop). As play starts it plays
/// `sequence` (a file of `assets/`) if `play_on_start`; at any time, sent `play` (from its
/// start, or on from where it was paused), `pause`, `stop` or `skip` (to its end), by an
/// event of the level or `events.send`. With `looping` it goes round from its start again
/// at its end, and never finishes. As it finishes (or is skipped) its class is told
/// (`on_sequence_finished`) and `when_finished`'s events are sent, from it, as an event
/// call is (Unreal: `OnFinished`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PlacedSequence {
    pub sequence: String,
    #[serde(skip_serializing_if = "is_false")]
    pub play_on_start: bool,
    #[serde(skip_serializing_if = "is_false")]
    pub looping: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub when_finished: Vec<EventCall>,
}

/// What a model played before the active sequence first posed it in one of its clips
/// (none: nothing), put back by [`restore_state`].
#[derive(Clone, Debug)]
pub struct PlayedBefore(Option<GoingOn>);

/// The sequence open in the editor's Sequencer / being played back.
#[derive(Resource, Debug, Default)]
pub struct ActiveSequence {
    pub sequence: Sequence,
    pub time: f32,
    pub playing: bool,
    pub looping: bool,
    /// Set when the time was changed by hand, so the pose is re-applied.
    pub scrubbed: bool,
    /// Restrict bone tracks to the skeleton driven by this AnimationPlayer.
    pub binding: Option<Entity>,
    /// Counts the times it put objects where its tracks say, so the editor's undo history
    /// takes those moves as the sequence's, not as edits, whenever in a frame they're made.
    pub poses: u32,
    /// Where each object it moved was before it first moved it (Unreal: the Sequencer's
    /// pre-animated state), put back by [`restore_state`] and seen by
    /// [`crate::level::collect_level`], so a level saved while it's posed is saved as it was.
    pub before: HashMap<Entity, Transform>,
    /// What each model it posed in a clip played before (by the model), put back by
    /// [`restore_state`], and as the playhead goes before the model's first clip.
    pub clips_before: HashMap<Entity, PlayedBefore>,
}

/// Puts every object the active sequence moved back where it was before it first moved it,
/// and forgets those places (Unreal: Sequencer's Restore State, as it closes or Play starts).
/// Scrubbed again, it moves them again.
pub fn restore_state(world: &mut World) {
    let Some(mut active) = world.get_resource_mut::<ActiveSequence>() else { return };
    let clips = std::mem::take(&mut active.clips_before);
    for (model, before) in clips {
        play_again(world, model, before.0);
    }
    let Some(mut active) = world.get_resource_mut::<ActiveSequence>() else { return };
    if active.before.is_empty() {
        return;
    }
    let before = std::mem::take(&mut active.before);
    // (Put back by the sequence, not by hand: the editor's undo history takes it so.)
    active.poses = active.poses.wrapping_add(1);
    for (entity, transform) in before {
        if let Some(mut now) = world.get_mut::<Transform>(entity) {
            *now = transform;
        }
    }
}

/// Registers the active sequence and what Stop does to it ([`forget_play_poses`]).
pub(crate) fn build(app: &mut App) {
    app.init_resource::<ActiveSequence>()
        .add_systems(OnExit(crate::EngineMode::Playing), forget_play_poses.in_set(crate::actor::StopSet::Revive));
}

/// Stop: where the sequence found objects while playing was the game's, not the level's
/// (Stop puts the level's back, `StopSet::Restore`), so it's forgotten, and it stops
/// playing. Scrubbed again, it finds them where the level has them.
pub fn forget_play_poses(mut active: ResMut<ActiveSequence>) {
    if !active.before.is_empty() {
        active.before.clear();
    }
    if !active.clips_before.is_empty() {
        active.clips_before.clear();
    }
    if active.playing {
        active.playing = false;
    }
}

/// Runs `look` with every object the active sequence moved where it was before, and puts
/// them where the sequence has them again after, all in one go: what's seen (a level
/// collected to be saved) is the level as it is without the sequence.
pub fn with_state_restored<T>(world: &mut World, look: impl FnOnce(&mut World) -> T) -> T {
    let before: Vec<(Entity, Transform)> = world
        .get_resource::<ActiveSequence>()
        .map(|active| active.before.iter().map(|(e, t)| (*e, *t)).collect())
        .unwrap_or_default();
    // (Not as a change: put back before anything else looks, nothing moved.)
    let mut posed = Vec::with_capacity(before.len());
    for (entity, transform) in before {
        if let Some(mut now) = world.get_mut::<Transform>(entity) {
            posed.push((entity, std::mem::replace(now.bypass_change_detection(), transform)));
        }
    }
    let seen = look(world);
    for (entity, transform) in posed {
        if let Some(mut now) = world.get_mut::<Transform>(entity) {
            *now.bypass_change_detection() = transform;
        }
    }
    seen
}

/// Applies the active sequence as it is at its playhead, when it plays or the playhead was
/// moved: named objects and bones put where its move tracks say, and the models of its
/// clips posed in them (held there, as a scrub; Unreal: Sequencer evaluating its tracks).
/// An ordinary system that only asks for the world to itself (a command, applied before
/// the systems ordered after it) in a frame that poses: with no sequence open, or one
/// that's still, the other systems run beside it, not stopped each frame for it.
pub fn drive_active_sequence(time: Option<Res<Time>>, active: Option<ResMut<ActiveSequence>>, mut commands: Commands) {
    let Some(mut active) = active else { return };
    // (Read without counting as a change.)
    if !active.playing && !active.scrubbed {
        return;
    }
    let dt = time.map_or(0.0, |time| time.delta_secs());
    let length = active.sequence.length.max(0.001);
    if active.playing {
        active.time += dt;
        if active.time > length {
            if active.looping {
                active.time %= length;
            } else {
                active.time = length;
                active.playing = false;
            }
        }
    }
    active.scrubbed = false;
    let time = active.time;
    commands.queue(move |world: &mut World| pose_at(world, time));
}

/// The active sequence's moves and clips put as they are at `time`.
fn pose_at(world: &mut World, time: f32) {
    let Some(active) = world.get_resource::<ActiveSequence>() else { return };
    if !active.sequence.tracks.is_empty() {
        pose_moves(world, time);
    }
    let active = world.resource::<ActiveSequence>();
    if !active.sequence.animations.is_empty() || !active.clips_before.is_empty() {
        pose_clips(world, time);
    }
}

/// Puts the objects and bones of the active sequence's move tracks where they are at `t`.
fn pose_moves(world: &mut World, t: f32) {
    world.resource_scope(|world, mut active: Mut<ActiveSequence>| {
        active.poses = active.poses.wrapping_add(1);
        let binding = active.binding;
        let ActiveSequence { sequence, before, .. } = &mut *active;
        let tracks = &sequence.tracks;
        let mut by_id: HashMap<u128, usize> = HashMap::new();
        let mut by_name: HashMap<&str, usize> = HashMap::new();
        for (i, track) in tracks.iter().enumerate() {
            match track.target_id {
                Some(id) => {
                    by_id.insert(id, i);
                }
                None => {
                    if let Some(name) = track.target.last() {
                        by_name.insert(name.as_str(), i);
                    }
                }
            }
        }

        let mut targets = world.query::<(Entity, Option<&Name>, Option<&AnimationTarget>, &mut Transform)>();
        for (entity, name, target, mut transform) in targets.iter_mut(world) {
            let index = match target {
                Some(target) if binding.is_none_or(|b| b == target.player) => {
                    by_id.get(&target.id.0.as_u128()).copied()
                }
                _ => None,
            }
            .or_else(|| name.and_then(|n| by_name.get(n.as_str()).copied()));

            if let Some(sample) = index.and_then(|i| tracks[i].sample(t)) {
                before.entry(entity).or_insert(*transform);
                *transform = sample;
            }
        }
    });
}

/// The first object of the level called `name`.
fn named(world: &mut World, name: &str) -> Option<Entity> {
    if name.is_empty() {
        return None;
    }
    let mut objects = world.query_filtered::<(Entity, &Name), With<LevelObject>>();
    objects.iter(world).find(|(_, n)| n.as_str() == name).map(|(e, _)| e)
}

/// Poses the model of each object with a clip of the active sequence at `t` in it, where it
/// is in it then (held there: its playhead moves it); one with no clip there any more plays
/// what it played before again. A model playing animation states isn't posed.
fn pose_clips(world: &mut World, t: f32) {
    let keys: Vec<AnimationKey> = world.resource::<ActiveSequence>().sequence.animations_at(t).into_iter().cloned().collect();
    let mut posed = Vec::new();
    for key in keys {
        let Some(model) = named(world, &key.object).and_then(|object| states::model_of(world, object)) else { continue };
        if world.get::<states::StatesPlay>(model).is_some() {
            continue;
        }
        let Some(library) = world.get::<AnimationLibrary>(model) else { continue };
        let (Some(player), Some(entry)) = (library.player, library.clips.get(&key.clip)) else { continue };
        let (node, clip) = (entry.node, entry.clip.clone());
        if !world.resource::<ActiveSequence>().clips_before.contains_key(&model) {
            let before = world.get::<AnimationPlayer>(player).and_then(|p| library.playing_on(p));
            world.resource_mut::<ActiveSequence>().clips_before.insert(model, PlayedBefore(before));
        }
        let length = world.get_resource::<Assets<AnimationClip>>().and_then(|clips| clips.get(&clip)).map_or(0.0, AnimationClip::duration);
        let into = (t - key.time).max(0.0);
        let at = if key.looping && length > 0.0 { into % length } else { into.min(length) };
        let mut players = world.query::<(&mut AnimationPlayer, &mut AnimationTransitions)>();
        let Ok((mut player, mut transitions)) = players.get_mut(world, player) else { continue };
        let playing = transitions.get_main_animation() == Some(node) && player.animation(node).is_some();
        if !playing {
            // A cut to it: nothing else plays (a paused clip would stay mixed in).
            player.stop_all();
        }
        let active = if playing { player.animation_mut(node).expect("looked at") } else { transitions.play(&mut player, node, Duration::ZERO) };
        active.set_repeat(if key.looping { RepeatAnimation::Forever } else { RepeatAnimation::Never }).seek_to(at).pause();
        posed.push(model);
    }
    let mut active = world.resource_mut::<ActiveSequence>();
    let gone: Vec<Entity> = active.clips_before.keys().filter(|model| !posed.contains(model)).copied().collect();
    let again: Vec<(Entity, PlayedBefore)> = gone.into_iter().filter_map(|model| Some((model, active.clips_before.remove(&model)?))).collect();
    for (model, before) in again {
        play_again(world, model, before.0);
    }
}

/// Has `model` play what it played before (none: nothing).
fn play_again(world: &mut World, model: Entity, before: Option<GoingOn>) {
    let Some(library) = world.get::<AnimationLibrary>(model) else { return };
    let Some(player) = library.player else { return };
    let entry = before.as_ref().and_then(|going_on| Some((going_on, library.clips.get(&going_on.name)?.node)));
    let mut players = world.query::<(&mut AnimationPlayer, &mut AnimationTransitions)>();
    let Ok((mut player, mut transitions)) = players.get_mut(world, player) else { return };
    player.stop_all();
    match entry {
        Some((going_on, node)) => {
            let active = transitions.play(&mut player, node, Duration::ZERO);
            active.set_repeat(going_on.repeat).set_speed(going_on.speed).seek_to(going_on.at);
            if going_on.paused {
                active.pause();
            } else {
                active.resume();
            }
        }
        None => {}
    }
}

/// What the camera cuts of the active sequence show at its playhead, as playing it does:
/// the view through the object cut to (a placed Camera's with its field of view and the
/// aspect ratio it holds, any other as it faces with `own`'s field of view), blending in
/// from the cut before it over its blend (from `own`, the view without a cut, before the
/// first), on a screen `screen` wide over its height; with the name of the object. None
/// before the first cut, or when the object cut to isn't in the level. For tools: the
/// editor's Timeline shows it in the viewport (Unreal: Sequencer's Lock Viewport to Camera
/// Cuts).
pub fn cut_view(world: &mut World, own: CameraView, screen: f32) -> Option<(String, CameraView)> {
    let active = world.get_resource::<ActiveSequence>()?;
    let time = active.time;
    let mut cuts: Vec<CameraCut> = active.sequence.camera_cuts.iter().filter(|cut| cut.time <= time).cloned().collect();
    cuts.sort_by(|a, b| a.time.total_cmp(&b.time));
    let cut = cuts.pop()?;
    let mut view = |name: &str| {
        let object = named(world, name)?;
        crate::actor::see_through::view_from(world, object, own.fov, screen)
    };
    let to = view(&cut.camera)?;
    let along = if cut.blend > 0.0 { (time - cut.time) / cut.blend } else { 1.0 };
    let shown = if along < 1.0 {
        let from = cuts.last().and_then(|before| view(&before.camera)).unwrap_or(own);
        from.mix(to, Ease::InOut.apply(along))
    } else {
        to
    };
    Some((cut.camera, shown))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The Timeline's sequence doesn't stop every other system each frame (an exclusive
    /// system, roadmap item 47): only a frame that poses takes the world to itself.
    #[test]
    fn a_still_sequence_lets_other_systems_run_beside_it() {
        assert!(!IntoSystem::into_system(drive_active_sequence).is_exclusive());
        let mut app = App::new();
        app.init_resource::<Time>().init_resource::<ActiveSequence>().add_systems(Update, drive_active_sequence);
        let door = app.world_mut().spawn((Name::new("Door"), Transform::from_xyz(5.0, 0.0, 0.0))).id();
        let mut sequence = Sequence::default();
        sequence.key_transform("Door", 0.0, &Transform::from_xyz(0.0, 2.0, 0.0));
        app.world_mut().insert_resource(ActiveSequence { sequence, ..default() });
        app.update();
        let at = |app: &App| app.world().get::<Transform>(door).unwrap().translation;
        assert_eq!((at(&app), app.world().resource::<ActiveSequence>().poses), (Vec3::new(5.0, 0.0, 0.0), 0), "still: nothing posed");
        app.world_mut().resource_mut::<ActiveSequence>().scrubbed = true;
        app.update();
        assert_eq!((at(&app), app.world().resource::<ActiveSequence>().poses), (Vec3::new(0.0, 2.0, 0.0), 1), "scrubbed: posed in the same frame");
    }

    #[test]
    fn what_it_moved_goes_back_and_is_seen_where_it_was() {
        let mut app = App::new();
        app.init_resource::<Time>().init_resource::<ActiveSequence>().add_systems(Update, drive_active_sequence);
        let door = app.world_mut().spawn((Name::new("Door"), Transform::from_xyz(5.0, 0.0, 0.0))).id();
        let other = app.world_mut().spawn((Name::new("Lamp"), Transform::from_xyz(1.0, 0.0, 0.0))).id();
        let mut sequence = Sequence::default();
        sequence.key_transform("Door", 0.0, &Transform::from_xyz(0.0, 2.0, 0.0));
        app.world_mut().insert_resource(ActiveSequence { sequence, scrubbed: true, ..default() });
        let at = |app: &mut App, e: Entity| app.world().get::<Transform>(e).unwrap().translation;
        app.update();
        assert_eq!(at(&mut app, door), Vec3::new(0.0, 2.0, 0.0), "posed");
        // Posed again, where it was first is still where it was.
        app.world_mut().resource_mut::<ActiveSequence>().scrubbed = true;
        app.update();
        assert_eq!(app.world().resource::<ActiveSequence>().before.len(), 1, "the lamp isn't in it");

        let seen = with_state_restored(app.world_mut(), |world| world.get::<Transform>(door).unwrap().translation);
        assert_eq!(seen, Vec3::new(5.0, 0.0, 0.0));
        assert_eq!(at(&mut app, door), Vec3::new(0.0, 2.0, 0.0), "and posed again after");

        let poses = app.world().resource::<ActiveSequence>().poses;
        restore_state(app.world_mut());
        assert_eq!((at(&mut app, door), at(&mut app, other)), (Vec3::new(5.0, 0.0, 0.0), Vec3::new(1.0, 0.0, 0.0)));
        let active = app.world().resource::<ActiveSequence>();
        assert!(active.before.is_empty() && active.poses != poses, "forgotten, and counted as the sequence's");
    }

    #[test]
    fn what_it_moved_while_playing_is_forgotten_at_stop_and_the_level_saved_as_placed() {
        use crate::{level::{collect_level, spawn_object}, testing};
        let mut app = testing::test_app(60.0);
        build(&mut app);
        app.add_systems(Update, drive_active_sequence);
        testing::stop(&mut app);
        let mut data = testing::solid(crate::level::Shape::Cuboid { size: [1.0; 3] }, Transform::from_xyz(5.0, 0.0, 0.0));
        data.name = "Door".into();
        let door = spawn_object(app.world_mut(), &data);
        app.update();
        let placed = collect_level(app.world_mut(), "").objects;
        app.world_mut().resource_mut::<NextState<crate::EngineMode>>().set(crate::EngineMode::Playing);
        for _ in 0..5 {
            app.update();
        }
        // The game moves it, then the Timeline is scrubbed (or played) while playing.
        app.world_mut().get_mut::<Transform>(door).unwrap().translation = Vec3::new(9.0, 0.0, 0.0);
        let mut sequence = Sequence::default();
        sequence.key_transform("Door", 0.0, &Transform::from_xyz(0.0, 2.0, 0.0));
        app.world_mut().insert_resource(ActiveSequence { sequence, scrubbed: true, ..default() });
        app.update();
        assert_eq!(app.world().resource::<ActiveSequence>().before.len(), 1, "posed while playing");

        testing::stop(&mut app);
        assert!(app.world().resource::<ActiveSequence>().before.is_empty(), "the game's place forgotten");
        assert_eq!(collect_level(app.world_mut(), "").objects, placed, "saved where the level has it");
        restore_state(app.world_mut());
        let door = app.world_mut().query::<(Entity, &Name)>().iter(app.world()).find(|(_, n)| n.as_str() == "Door").unwrap().0;
        assert_eq!(app.world().get::<Transform>(door).unwrap().translation, Vec3::new(5.0, 0.0, 0.0), "and stays there");
    }

    /// An app with a model called "Man" that plays Idle (its bone at x 0); Walk puts it at
    /// x 2 (1 s), Run at x 4 (0.5 s): the app, the model and its player.
    fn man() -> (App, Entity, Entity, Entity) {
        use bevy::{animation::animated_field, gltf::Gltf, math::curve::{ConstantCurve, Interval}};
        use crate::{anim::{AnimPlugin, ClipEntry}, import::ModelImports, level::{spawn_object, LevelObjectData, ObjectKind}, testing::test_app_with};
        let mut app = test_app_with(60.0, (bevy::animation::AnimationPlugin, AnimPlugin));
        app.init_asset::<Gltf>().init_resource::<ModelImports>();
        let kind = ObjectKind::Model { path: "Man.glb".into(), animated: true, autoplay: Some("Idle".into()) };
        let object = spawn_object(app.world_mut(), &LevelObjectData::new("Man", Transform::IDENTITY, kind));
        let world = app.world_mut();
        let bone_id = AnimationTargetId::from_name(&Name::new("Bone"));
        let mut graph = AnimationGraph::new();
        let mut clips = HashMap::new();
        for (name, seconds, x) in [("Idle", 1.0, 0.0), ("Walk", 1.0, 2.0), ("Run", 0.5, 4.0)] {
            let mut clip = AnimationClip::default();
            let curve = ConstantCurve::new(Interval::new(0.0, seconds).unwrap(), Vec3::X * x);
            clip.add_curve_to_target(bone_id, AnimatableCurve::new(animated_field!(Transform::translation), curve));
            clip.set_duration(seconds);
            let clip = world.resource_mut::<Assets<AnimationClip>>().add(clip);
            clips.insert(name.to_owned(), ClipEntry { node: graph.add_clip(clip.clone(), 1.0, graph.root), clip });
        }
        let graph = world.resource_mut::<Assets<AnimationGraph>>().add(graph);
        world.entity_mut(object).insert(AnimationLibrary { graph, clips, player: None });
        let armature = world.spawn((Name::new("Armature"), AnimationPlayer::default(), Transform::default(), ChildOf(object))).id();
        let bone = world.spawn((Name::new("Bone"), Transform::default(), AnimationTarget { id: bone_id, player: armature }, ChildOf(armature))).id();
        app.update();
        app.update();
        (app, object, armature, bone)
    }

    /// The playhead at `time`, as a scrub, and a frame more for the pose to settle.
    fn scrub(app: &mut App, time: f32) {
        let mut active = app.world_mut().resource_mut::<ActiveSequence>();
        (active.time, active.scrubbed) = (time, true);
        app.update();
        app.update();
    }

    #[test]
    fn a_scrub_poses_models_in_their_clips_and_what_they_played_comes_back() {
        let (mut app, man, armature, bone) = man();
        let x = |app: &App| app.world().get::<Transform>(bone).unwrap().translation.x;
        assert_eq!(x(&app), 0.0, "Idle");
        let clip = |time: f32, clip: &str, looping: bool| AnimationKey { time, object: "Man".into(), clip: clip.into(), looping, blend: 0.0 };
        let sequence = Sequence { length: 4.0, animations: vec![clip(1.0, "Walk", false), clip(2.0, "Run", true)], ..default() };
        app.world_mut().insert_resource(ActiveSequence { sequence, ..default() });
        let node = |app: &App, name: &str| app.world().get::<AnimationLibrary>(man).unwrap().clips[name].node;
        let at = |app: &App, name: &str| {
            let player = app.world().get::<AnimationPlayer>(armature).unwrap();
            player.animation(node(app, name)).map(|clip| (clip.seek_time(), clip.is_paused()))
        };

        scrub(&mut app, 1.5);
        assert_eq!(x(&app), 2.0, "in Walk");
        assert_eq!(at(&app, "Walk"), Some((0.5, true)), "held half a second in");
        assert_eq!(at(&app, "Idle"), None, "nothing else mixed in");
        scrub(&mut app, 2.7);
        assert_eq!(x(&app), 4.0, "in Run");
        let (seek, _) = at(&app, "Run").unwrap();
        assert!((seek - 0.2).abs() < 1e-4, "round its loop: {seek}");
        scrub(&mut app, 0.5);
        assert_eq!(x(&app), 0.0, "before its first clip: Idle again");
        assert_eq!(at(&app, "Idle").map(|(_, paused)| paused), Some(false), "playing as it was");
        assert!(app.world().resource::<ActiveSequence>().clips_before.is_empty());

        scrub(&mut app, 1.2);
        assert_eq!(x(&app), 2.0);
        restore_state(app.world_mut());
        app.update();
        assert_eq!(x(&app), 0.0, "Restore State: Idle again");
        assert!(app.world().resource::<ActiveSequence>().clips_before.is_empty());
    }

    #[test]
    fn the_view_through_the_cut_blends_from_the_one_before() {
        use crate::{cctv::SecurityCamera, level::{spawn_object, LevelObjectData, ObjectKind}, testing::test_app};
        let mut app = test_app(60.0);
        let camera = |held: bool| ObjectKind::Camera(SecurityCamera { fov: 50.0, letterbox: held, aspect_ratio: 2.0, ..default() });
        spawn_object(app.world_mut(), &LevelObjectData::new("A", Transform::from_xyz(2.0, 0.0, 0.0), camera(false)));
        spawn_object(app.world_mut(), &LevelObjectData::new("B", Transform::from_xyz(4.0, 0.0, 0.0), camera(true)));
        app.update();
        let cut = |time: f32, camera: &str, blend: f32| CameraCut { time, camera: camera.into(), blend };
        let sequence = Sequence { camera_cuts: vec![cut(2.0, "B", 1.0), cut(1.0, "A", 0.0)], ..default() };
        app.world_mut().insert_resource(ActiveSequence { sequence, ..default() });
        let own = CameraView { at: Transform::IDENTITY, fov: 1.0, frame: Vec2::ONE };
        let mut view_at = |time: f32| {
            app.world_mut().resource_mut::<ActiveSequence>().time = time;
            cut_view(app.world_mut(), own, 1.0).map(|(name, view)| (name, view.at.translation.x, view.frame))
        };
        assert_eq!(view_at(0.5), None, "before the first cut");
        assert_eq!(view_at(1.5), Some(("A".into(), 2.0, Vec2::ONE)), "a cut, in any order of keys");
        let (name, x, frame) = view_at(2.5).unwrap();
        assert_eq!(name, "B");
        assert!((x - 3.0).abs() < 1e-4 && (frame.y - 0.75).abs() < 1e-4, "halfway from A, eased: {x}, {frame}");
        assert_eq!(view_at(3.5), Some(("B".into(), 4.0, Vec2::new(1.0, 0.5))), "through B, its bars on a square screen");
    }

    #[test]
    fn keys_in_effect_at_a_time() {
        let cut = |time: f32, camera: &str| CameraCut { time, camera: camera.into(), blend: 0.0 };
        let clip = |time: f32, object: &str, clip: &str| AnimationKey { time, object: object.into(), clip: clip.into(), ..default() };
        let sequence = Sequence {
            camera_cuts: vec![cut(2.0, "B"), cut(0.0, "A")],
            animations: vec![clip(0.0, "Man", "Idle"), clip(1.0, "Man", "Walk"), clip(0.5, "Dog", "Sit")],
            subtitles: vec![SubtitleKey { time: 1.0, text: "Hi.".into(), seconds: 2.0 }],
            ..default()
        };
        assert_eq!(sequence.camera_cut_at(1.0).map(|c| c.camera.as_str()), Some("A"));
        assert_eq!(sequence.camera_cut_at(2.5).map(|c| c.camera.as_str()), Some("B"), "in any order");
        assert_eq!(sequence.camera_cut_at(-1.0), None);
        let clips: Vec<&str> = sequence.animations_at(1.5).iter().map(|k| k.clip.as_str()).collect();
        assert_eq!(clips, ["Walk", "Sit"]);
        assert_eq!(sequence.animations_at(0.2).len(), 1);
        assert_eq!(sequence.subtitle_at(2.5).map(|(k, left)| (k.text.as_str(), left)), Some(("Hi.", 0.5)));
        assert_eq!(sequence.subtitle_at(3.0), None, "over");
        assert_eq!(sequence.subtitle_at(0.5), None, "not yet");
    }

    #[test]
    fn an_older_file_reads_with_no_other_tracks_and_a_new_one_reads_back() {
        let old = Sequence::from_text(r#"(name: "Door", length: 2.0, fps: 30.0, tracks: [])"#).unwrap();
        assert!(old.camera_cuts.is_empty() && old.sounds.is_empty() && old.events.is_empty() && old.blend_out == 0.0);
        let sequence = Sequence {
            camera_cuts: vec![CameraCut { time: 0.0, camera: "Shot".into(), blend: 1.0 }],
            sounds: vec![SoundKey { time: 0.5, sound: "Sounds/line.wav".into(), object: "Man".into(), ..default() }],
            subtitles: vec![SubtitleKey { time: 0.5, text: "Who's there?".into(), seconds: 1.5 }],
            events: vec![EventKey { time: 1.0, object: "Lamp".into(), event: "turn_off".into() }],
            animations: vec![AnimationKey { time: 0.0, object: "Man".into(), clip: "Walk".into(), looping: true, blend: 0.2 }],
            blend_out: 0.5,
            ..default()
        };
        let text = ron::ser::to_string_pretty(&sequence, ron::ser::PrettyConfig::default()).unwrap();
        let read = Sequence::from_text(&text).unwrap();
        assert_eq!(
            (read.camera_cuts, read.sounds, read.subtitles, read.events, read.animations, read.blend_out),
            (sequence.camera_cuts, sequence.sounds, sequence.subtitles, sequence.events, sequence.animations, 0.5)
        );
        assert!(!text.contains("group") && !text.contains("looping: false"), "what's as usual is left out: {text}");
    }
}
