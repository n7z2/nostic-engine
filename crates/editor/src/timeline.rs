//! The **Timeline** tab: the sequence open in it, its tracks down the left and their keys
//! along a timeline on the right, the playhead over them. (Unreal: the Sequencer, a Level
//! Sequence open in it.)
//!
//! - **+ Track** adds a Camera Cuts, Subtitles or Sounds track, or an object of the level
//!   with its Move track; an object's own **+** adds its Animation, Sound and Events
//!   tracks (Unreal: + Track, an actor bound to the sequence and the tracks under it).
//! - A track's key button (or Enter, the track chosen) adds a key at the playhead: a Move
//!   key where the object is now, a cut to the Camera selected in the level, a clip of its
//!   model, the sound chosen in Assets, a line, an event the object answers.
//! - Keys are chosen with a click (Ctrl or Shift adds or takes one away), dragged along the
//!   timeline in the sequence's frames, deleted with Delete (with no key chosen, Delete
//!   deletes the chosen track); a track's right-click menu has Add Key and Delete Track.
//!   The chosen key's settings are under Key on the right, the sequence's own (Length,
//!   Frame Rate, Blend Out) under Sequence.
//! - The playhead is dragged on the ruler; To Start, Play (Space), Stop, To End and Loop
//!   preview it in the viewport: its moves, models posed in their clips (`ActiveSequence`),
//!   the view through its camera cut with the eye on the Camera Cuts track on, and its
//!   subtitle line (`timeline_view`). Its sounds stay silent.
//! - A change counts at once and is written to its file once it's let go of, as the
//!   Animation States tab's; Undo and Redo are its own while it has the keys. A sequence
//!   with no file yet (a clip baked from Properties) is written with Save As.

use std::path::Path;

use bevy::{animation::AnimationTarget, ecs::world::CommandQueue, prelude::*};
use bevy_egui::egui;
use nos_engine::{
    actor::answered_by,
    anim::{
        sequence::{ActiveSequence, AnimationKey, CameraCut, EventKey, Interp, Sequence, SoundKey, SubtitleKey, TransformKey, TransformTrack, SEQUENCE_EXTENSION},
        AnimationLibrary,
    },
    level::{LevelObject, ObjectKind},
    project::{ProjectSettings, ProjectSound},
};

use crate::{
    asset_picker::Library,
    content::{after_move, copy_name, is_fixed, join, kind_of, ContentKind},
    details::{self, Files, Panel},
    details_view::DetailsViewOptions,
    layout::EditorTab,
    number_field::number,
    property_menu,
    references::is_in,
    theme::{self, icons},
    thumbs::Thumbnails,
    ui::{assets_root, EditorHidden, EditorState},
};

/// How many undo steps it keeps.
const STEPS: usize = 200;

/// This panel's name for what's kept between frames (`property_menu`, `details_view`).
const PANEL: &str = "timeline";

/// How wide the side with the key's and the sequence's settings is at first.
const SIDE: f32 = 300.0;

/// How wide the column of track names is.
const NAMES: f32 = 220.0;

/// How tall a track's row and the ruler are.
const ROW: f32 = 22.0;
const RULER: f32 = 24.0;

/// Room left of the timeline's start and right of its end, so keys there can be grabbed,
/// and for the scroll bar on the right.
const EDGE: f32 = 10.0;
const SCROLL_BAR: f32 = 12.0;

/// How near the mouse must be to a key to grab it, in points.
const GRAB: f32 = 6.0;

/// A track of the sequence, as a row of the tab. Unreal: a track, under a binding for an
/// object's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Track {
    /// Which view the player sees, from when (Unreal: the Camera Cut track).
    CameraCuts,
    /// Lines of text told to the game as subtitles.
    Subtitles,
    /// Sounds heard everywhere (Unreal: a master Audio track).
    Sounds,
    /// An object of the level, by its name: the heading of its tracks (Unreal: a binding).
    Object(String),
    /// Where the object is at each key (Unreal: its Transform track).
    Move(String),
    /// A bone's moves, a clip baked from a model: the sequence's track with that number.
    Bone(usize),
    /// The clips its model plays (Unreal: a Skeletal Animation track).
    Animation(String),
    /// Sounds played on it, following it (Unreal: an Audio track on the binding).
    ObjectSounds(String),
    /// Events sent to it (Unreal: an Event track).
    Events(String),
}

impl Track {
    /// The object it's of.
    pub(crate) fn object(&self) -> Option<&str> {
        match self {
            Self::Object(name) | Self::Move(name) | Self::Animation(name) | Self::ObjectSounds(name) | Self::Events(name) => Some(name),
            _ => None,
        }
    }

    fn name(&self, sequence: &Sequence) -> String {
        match self {
            Self::CameraCuts => "Camera Cuts".into(),
            Self::Subtitles => "Subtitles".into(),
            Self::Sounds => "Sounds".into(),
            Self::Object(name) => name.clone(),
            Self::Move(_) => "Move".into(),
            Self::Bone(track) => sequence.tracks.get(*track).map(TransformTrack::label).unwrap_or_default(),
            Self::Animation(_) => "Animation".into(),
            Self::ObjectSounds(_) => "Sound".into(),
            Self::Events(_) => "Events".into(),
        }
    }

    fn icon(&self) -> &'static str {
        match self {
            Self::CameraCuts => icons::VIDEO_CAMERA,
            Self::Subtitles => icons::CLOSED_CAPTIONING,
            Self::Sounds | Self::ObjectSounds(_) => icons::SPEAKER_HIGH,
            Self::Object(_) => icons::CUBE,
            Self::Move(_) => icons::ARROWS_OUT_CARDINAL,
            Self::Bone(_) => icons::BONE,
            Self::Animation(_) => icons::PERSON_SIMPLE_WALK,
            Self::Events(_) => icons::LIGHTNING,
        }
    }

    fn colour(&self) -> egui::Color32 {
        match self {
            Self::CameraCuts => theme::kind::SKY,
            Self::Subtitles => theme::kind::DATA,
            Self::Sounds | Self::ObjectSounds(_) => theme::kind::SOUND,
            Self::Object(_) | Self::Bone(_) => theme::kind::MODEL,
            Self::Move(_) => theme::kind::SHAPE,
            Self::Animation(_) => theme::kind::CHARACTER,
            Self::Events(_) => theme::kind::EVENT,
        }
    }

    fn hint(&self) -> &'static str {
        match self {
            Self::CameraCuts => "Which view the player sees from each key: a Camera's, blended from the view before",
            Self::Subtitles => "Lines told to the game's classes as subtitles (on_subtitle), each for its seconds",
            Self::Sounds => "Sounds heard everywhere, each from its key",
            Self::Object(_) => "An object of the level, by its name: its tracks are under it",
            Self::Move(_) => "Where the object is at each key, moving in between",
            Self::Bone(_) => "A bone's moves, baked from a clip",
            Self::Animation(_) => "The clip its model plays from each key",
            Self::ObjectSounds(_) => "Sounds played on the object, following it",
            Self::Events(_) => "Events sent to the object as play passes each key, as events.send sends one",
        }
    }

    /// It's an object's own track, shown under its heading.
    fn is_under(&self) -> bool {
        matches!(self, Self::Move(_) | Self::Animation(_) | Self::ObjectSounds(_) | Self::Events(_))
    }
}

/// A key of the sequence: which of its lists, and where in it. Unreal: a key or a section.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Key {
    Cut(usize),
    Subtitle(usize),
    Sound(usize),
    Animation(usize),
    Event(usize),
    /// A key of a move track (an object's or a bone's): the track, the key.
    Move(usize, usize),
}

/// What a new key takes from the level and Assets ([`add_key`]).
#[derive(Clone, Debug, Default)]
pub(crate) struct Defaults {
    /// A Camera to cut to: the one selected in the level, else the level's first.
    pub camera: Option<String>,
    /// Where the track's object (or bone) is now, for a Move key.
    pub transform: Option<Transform>,
    /// The first clip of the track's object's model.
    pub clip: Option<String>,
    /// The first event the track's object answers.
    pub event: Option<String>,
    /// The sound chosen in Assets.
    pub sound: Option<String>,
}

/// The first move track of the object named `name` (not a bone's).
fn move_track(sequence: &Sequence, name: &str) -> Option<usize> {
    sequence.tracks.iter().position(|track| track.target_id.is_none() && track.label() == name)
}

/// The objects the sequence names, in the order they first come: its moves, clips, sounds
/// and events, then those of `added`.
fn objects(sequence: &Sequence, added: &[Track]) -> Vec<String> {
    let moved = sequence.tracks.iter().filter(|track| track.target_id.is_none()).map(TransformTrack::label);
    let animated = sequence.animations.iter().map(|key| key.object.clone());
    let sounded = sequence.sounds.iter().filter(|key| !key.object.is_empty()).map(|key| key.object.clone());
    let told = sequence.events.iter().map(|key| key.object.clone());
    let added = added.iter().filter_map(Track::object).map(str::to_owned);
    let mut names: Vec<String> = Vec::new();
    for name in moved.chain(animated).chain(sounded).chain(told).chain(added) {
        if !names.contains(&name) {
            names.push(name);
        }
    }
    names
}

/// The tab's rows: the sequence's tracks with keys, and those `added` that have none yet.
/// Camera Cuts, Subtitles and Sounds first, then each object with its own under it, then
/// the bones of a baked clip.
pub(crate) fn rows(sequence: &Sequence, added: &[Track]) -> Vec<Track> {
    let mut rows = Vec::new();
    let mut want = |track: Track, has: bool| {
        if has || added.contains(&track) {
            rows.push(track);
        }
    };
    want(Track::CameraCuts, !sequence.camera_cuts.is_empty());
    want(Track::Subtitles, !sequence.subtitles.is_empty());
    want(Track::Sounds, sequence.sounds.iter().any(|key| key.object.is_empty()));
    for object in objects(sequence, added) {
        rows.push(Track::Object(object.clone()));
        let mut want = |track: Track, has: bool| {
            if has || added.contains(&track) {
                rows.push(track);
            }
        };
        want(Track::Move(object.clone()), move_track(sequence, &object).is_some());
        want(Track::Animation(object.clone()), sequence.animations.iter().any(|key| key.object == object));
        want(Track::ObjectSounds(object.clone()), sequence.sounds.iter().any(|key| key.object == object));
        want(Track::Events(object.clone()), sequence.events.iter().any(|key| key.object == object));
    }
    let bones = sequence.tracks.iter().enumerate().filter(|(_, track)| track.target_id.is_some());
    rows.extend(bones.map(|(nth, _)| Track::Bone(nth)));
    rows
}

/// The keys on `track`.
pub(crate) fn keys_of(sequence: &Sequence, track: &Track) -> Vec<Key> {
    let all = |count: usize, key: fn(usize) -> Key| (0..count).map(key).collect::<Vec<_>>();
    let moves = |nth: usize| sequence.tracks.get(nth).map_or(Vec::new(), |track| (0..track.keys.len()).map(|key| Key::Move(nth, key)).collect());
    match track {
        Track::CameraCuts => all(sequence.camera_cuts.len(), Key::Cut),
        Track::Subtitles => all(sequence.subtitles.len(), Key::Subtitle),
        Track::Sounds => sequence.sounds.iter().enumerate().filter(|(_, key)| key.object.is_empty()).map(|(nth, _)| Key::Sound(nth)).collect(),
        Track::Object(_) => Vec::new(),
        Track::Move(object) => move_track(sequence, object).map_or(Vec::new(), moves),
        Track::Bone(nth) => moves(*nth),
        Track::Animation(object) => sequence.animations.iter().enumerate().filter(|(_, key)| key.object == *object).map(|(nth, _)| Key::Animation(nth)).collect(),
        Track::ObjectSounds(object) => sequence.sounds.iter().enumerate().filter(|(_, key)| key.object == *object).map(|(nth, _)| Key::Sound(nth)).collect(),
        Track::Events(object) => sequence.events.iter().enumerate().filter(|(_, key)| key.object == *object).map(|(nth, _)| Key::Event(nth)).collect(),
    }
}

/// When `key` is, if it's there.
pub(crate) fn time_of(sequence: &Sequence, key: Key) -> Option<f32> {
    match key {
        Key::Cut(nth) => sequence.camera_cuts.get(nth).map(|key| key.time),
        Key::Subtitle(nth) => sequence.subtitles.get(nth).map(|key| key.time),
        Key::Sound(nth) => sequence.sounds.get(nth).map(|key| key.time),
        Key::Animation(nth) => sequence.animations.get(nth).map(|key| key.time),
        Key::Event(nth) => sequence.events.get(nth).map(|key| key.time),
        Key::Move(track, nth) => sequence.tracks.get(track)?.keys.get(nth).map(|key| key.time),
    }
}

fn time_mut(sequence: &mut Sequence, key: Key) -> Option<&mut f32> {
    match key {
        Key::Cut(nth) => sequence.camera_cuts.get_mut(nth).map(|key| &mut key.time),
        Key::Subtitle(nth) => sequence.subtitles.get_mut(nth).map(|key| &mut key.time),
        Key::Sound(nth) => sequence.sounds.get_mut(nth).map(|key| &mut key.time),
        Key::Animation(nth) => sequence.animations.get_mut(nth).map(|key| &mut key.time),
        Key::Event(nth) => sequence.events.get_mut(nth).map(|key| &mut key.time),
        Key::Move(track, nth) => sequence.tracks.get_mut(track)?.keys.get_mut(nth).map(|key| &mut key.time),
    }
}

/// The track `key` is on.
pub(crate) fn track_of(sequence: &Sequence, key: Key) -> Option<Track> {
    Some(match key {
        Key::Cut(_) => Track::CameraCuts,
        Key::Subtitle(_) => Track::Subtitles,
        Key::Sound(nth) => match &sequence.sounds.get(nth)?.object {
            object if object.is_empty() => Track::Sounds,
            object => Track::ObjectSounds(object.clone()),
        },
        Key::Animation(nth) => Track::Animation(sequence.animations.get(nth)?.object.clone()),
        Key::Event(nth) => Track::Events(sequence.events.get(nth)?.object.clone()),
        Key::Move(nth, _) => {
            let track = sequence.tracks.get(nth)?;
            if track.target_id.is_some() { Track::Bone(nth) } else { Track::Move(track.label()) }
        }
    })
}

/// `seconds` on the nearest of `fps` frames.
pub(crate) fn snap(seconds: f32, fps: f32) -> f32 {
    let fps = if fps.is_finite() && fps >= 1.0 { fps } else { 30.0 };
    (seconds * fps).round() / fps
}

/// Puts each of `keys` `by` seconds from when it was (`from`), on a frame, within the
/// sequence. Move keys aren't put in order until [`sort_moves`].
pub(crate) fn move_keys(sequence: &mut Sequence, keys: &[(Key, f32)], by: f32) {
    let (fps, length) = (sequence.fps, sequence.length.max(0.0));
    for (key, from) in keys {
        let to = snap(from + by, fps).clamp(0.0, length);
        if let Some(time) = time_mut(sequence, *key) {
            *time = to;
        }
    }
}

/// Puts the keys of each move track in order of time (as playing them needs), `chosen`
/// following them.
pub(crate) fn sort_moves(sequence: &mut Sequence, chosen: &mut [Key]) {
    for (nth, track) in sequence.tracks.iter_mut().enumerate() {
        let mut order: Vec<usize> = (0..track.keys.len()).collect();
        order.sort_by(|a, b| track.keys[*a].time.total_cmp(&track.keys[*b].time));
        if order.iter().enumerate().all(|(at, was)| at == *was) {
            continue;
        }
        let keys = std::mem::take(&mut track.keys);
        track.keys = order.iter().map(|was| keys[*was].clone()).collect();
        for key in chosen.iter_mut() {
            if let Key::Move(of, at) = key {
                if *of == nth {
                    *at = order.iter().position(|was| was == at).unwrap_or(*at);
                }
            }
        }
    }
}

/// Deletes `keys`.
pub(crate) fn delete_keys(sequence: &mut Sequence, keys: &[Key]) {
    let mut keys = keys.to_vec();
    // The last first, so the others stay where they are.
    keys.sort_by(|a, b| b.cmp(a));
    keys.dedup();
    let gone = |list_len: usize, nth: usize| nth < list_len;
    for key in keys {
        match key {
            Key::Cut(nth) if gone(sequence.camera_cuts.len(), nth) => drop(sequence.camera_cuts.remove(nth)),
            Key::Subtitle(nth) if gone(sequence.subtitles.len(), nth) => drop(sequence.subtitles.remove(nth)),
            Key::Sound(nth) if gone(sequence.sounds.len(), nth) => drop(sequence.sounds.remove(nth)),
            Key::Animation(nth) if gone(sequence.animations.len(), nth) => drop(sequence.animations.remove(nth)),
            Key::Event(nth) if gone(sequence.events.len(), nth) => drop(sequence.events.remove(nth)),
            Key::Move(track, nth) => {
                if let Some(track) = sequence.tracks.get_mut(track).filter(|track| nth < track.keys.len()) {
                    track.keys.remove(nth);
                }
            }
            _ => {}
        }
    }
}

/// Adds `track`: an object comes with its Move track, as Unreal's comes with its
/// Transform track (kept in the file with no keys yet); the others are shown until they
/// have keys (`added`).
pub(crate) fn add_track(sequence: &mut Sequence, added: &mut Vec<Track>, track: Track) {
    match track {
        Track::Object(name) | Track::Move(name) => {
            if move_track(sequence, &name).is_none() {
                sequence.tracks.push(TransformTrack { target: vec![name], target_id: None, keys: Vec::new() });
            }
        }
        Track::Bone(_) => {}
        track => {
            if !added.contains(&track) {
                added.push(track);
            }
        }
    }
}

/// Deletes `track` with its keys; an object's heading deletes all of the object's.
pub(crate) fn delete_track(sequence: &mut Sequence, added: &mut Vec<Track>, track: &Track) {
    match track {
        Track::CameraCuts => sequence.camera_cuts.clear(),
        Track::Subtitles => sequence.subtitles.clear(),
        Track::Sounds => sequence.sounds.retain(|key| !key.object.is_empty()),
        Track::Object(name) => {
            sequence.tracks.retain(|track| track.target_id.is_some() || track.label() != *name);
            sequence.animations.retain(|key| key.object != *name);
            sequence.sounds.retain(|key| key.object != *name);
            sequence.events.retain(|key| key.object != *name);
            added.retain(|track| track.object() != Some(name));
        }
        Track::Move(name) => sequence.tracks.retain(|track| track.target_id.is_some() || track.label() != *name),
        Track::Bone(nth) => {
            if *nth < sequence.tracks.len() {
                sequence.tracks.remove(*nth);
            }
        }
        Track::Animation(name) => sequence.animations.retain(|key| key.object != *name),
        Track::ObjectSounds(name) => sequence.sounds.retain(|key| key.object != *name),
        Track::Events(name) => sequence.events.retain(|key| key.object != *name),
    }
    added.retain(|one| one != track);
}

/// Adds a key on `track` at `time` (on a frame), taking what it needs from `defaults` or
/// the key before it: the key it made. A Move key at a time that has one replaces it.
pub(crate) fn add_key(sequence: &mut Sequence, track: &Track, time: f32, defaults: &Defaults) -> Option<Key> {
    let time = snap(time, sequence.fps).clamp(0.0, sequence.length.max(0.0));
    let last = |list_len: usize| list_len - 1;
    Some(match track {
        Track::CameraCuts => {
            let before = sequence.camera_cut_at(time).map(|cut| cut.camera.clone());
            let camera = defaults.camera.clone().or(before).unwrap_or_default();
            sequence.camera_cuts.push(CameraCut { time, camera, blend: 0.0 });
            Key::Cut(last(sequence.camera_cuts.len()))
        }
        Track::Subtitles => {
            sequence.subtitles.push(SubtitleKey { time, text: "New line".into(), seconds: 2.0 });
            Key::Subtitle(last(sequence.subtitles.len()))
        }
        Track::Sounds | Track::ObjectSounds(_) => {
            let object = track.object().unwrap_or_default().to_owned();
            sequence.sounds.push(SoundKey { time, sound: defaults.sound.clone().unwrap_or_default(), object, ..default() });
            Key::Sound(last(sequence.sounds.len()))
        }
        Track::Animation(object) => {
            let before = sequence.animations.iter().filter(|key| key.object == *object).max_by(|a, b| a.time.total_cmp(&b.time)).map(|key| key.clip.clone());
            let clip = defaults.clip.clone().or(before).unwrap_or_default();
            sequence.animations.push(AnimationKey { time, object: object.clone(), clip, ..default() });
            Key::Animation(last(sequence.animations.len()))
        }
        Track::Events(object) => {
            sequence.events.push(EventKey { time, object: object.clone(), event: defaults.event.clone().unwrap_or_default() });
            Key::Event(last(sequence.events.len()))
        }
        Track::Move(_) | Track::Bone(_) => {
            let nth = match track {
                Track::Bone(nth) => *nth,
                _ => {
                    add_track(sequence, &mut Vec::new(), track.clone());
                    move_track(sequence, track.object()?)?
                }
            };
            let keys = &mut sequence.tracks.get_mut(nth)?;
            let at = defaults.transform.or_else(|| keys.sample(time)).unwrap_or_default();
            keys.set_key(TransformKey::from_transform(time, &at, Interp::Linear));
            Key::Move(nth, keys.keys.iter().position(|key| key.time == time)?)
        }
        Track::Object(_) => return None,
    })
}

/// When each of the keys of `track` ends, where it's a section with a length: a camera
/// cut and a clip at the next on the track (or the end), a line after its seconds.
fn ends(sequence: &Sequence, track: &Track, keys: &[Key]) -> Vec<Option<f32>> {
    let times: Vec<f32> = keys.iter().filter_map(|key| time_of(sequence, *key)).collect();
    let next = |time: f32| times.iter().copied().filter(|t| *t > time).fold(sequence.length.max(time), f32::min);
    keys.iter()
        .map(|key| match (track, key) {
            (Track::CameraCuts, Key::Cut(nth)) => sequence.camera_cuts.get(*nth).map(|key| next(key.time)),
            (Track::Animation(_), Key::Animation(nth)) => sequence.animations.get(*nth).map(|key| next(key.time)),
            (Track::Subtitles, Key::Subtitle(nth)) => sequence.subtitles.get(*nth).map(|key| key.time + key.seconds.max(0.0)),
            _ => None,
        })
        .collect()
}

/// What it was, to go back (or on) to, and what that undoes.
#[derive(Clone)]
struct Step {
    label: &'static str,
    sequence: Sequence,
}

/// Keys being dragged along the timeline: where the mouse went down, and each key with
/// when it was.
#[derive(Clone, Debug)]
struct Drag {
    from: f32,
    keys: Vec<(Key, f32)>,
}

/// The Timeline tab's own state; the sequence itself is the engine's [`ActiveSequence`],
/// which previews it.
#[derive(Default)]
pub struct Timeline {
    /// Its file in `assets/`; none for one not written yet (a clip baked).
    pub(crate) file: Option<String>,
    /// As it was before the change being dragged or typed, and what that change is called.
    held: Option<Sequence>,
    label: Option<&'static str>,
    undo: Vec<Step>,
    redo: Vec<Step>,
    /// The tab was clicked last: Undo, Redo and Delete are its own.
    focused: bool,
    /// Tracks added that have no keys yet.
    added: Vec<Track>,
    /// The keys chosen, and the track chosen (where Enter adds a key).
    pub(crate) chosen: Vec<Key>,
    pub(crate) track: Option<Track>,
    drag: Option<Drag>,
    /// The playhead is being dragged on the ruler.
    scrubbing: bool,
    /// The sequence as the tab left it: another put there (a clip baked) is one of its own.
    last: Option<Sequence>,
    search: String,
}

impl Timeline {
    /// Whether it has the keys (it was clicked last, or it opened a sequence).
    pub fn has_keys(&self) -> bool {
        self.focused
    }

    pub fn lose_keys(&mut self) {
        self.focused = false;
    }

    /// What Undo and Redo would take back or do again, while it has the keys.
    pub fn steps(&self) -> (Option<String>, Option<String>) {
        if !self.focused {
            return default();
        }
        (self.undo.last().map(|step| step.label.to_owned()), self.redo.last().map(|step| step.label.to_owned()))
    }

    /// Another sequence was put in the engine's place for it, not by the tab (a clip baked
    /// in Properties): that one is shown, with no file yet.
    fn follow(&mut self, now: &Sequence) {
        if self.last.as_ref().is_some_and(|last| last != now) {
            *self = Timeline { focused: self.focused, ..default() };
        }
    }

    /// Writes the change that was held, if it changed anything, as an undo step; its Move
    /// tracks in order first (a drag ended by Undo or the tab hidden isn't sorted yet).
    fn finish(&mut self, now: &mut Sequence, root: &Path) -> Result<(), String> {
        let label = self.label.take().unwrap_or("Change Key");
        let Some(held) = self.held.take() else { return Ok(()) };
        self.drag = None;
        sort_moves(now, &mut self.chosen);
        if held == *now {
            return Ok(());
        }
        self.undo.push(Step { label, sequence: held });
        if self.undo.len() > STEPS {
            self.undo.remove(0);
        }
        self.redo.clear();
        self.write(now, root)
    }

    fn write(&self, now: &Sequence, root: &Path) -> Result<(), String> {
        match &self.file {
            Some(file) => now.save_ron(&root.join(file)).map_err(|why| format!("Couldn't write {file}: {why}")),
            None => Ok(()),
        }
    }
}

/// What the tab's buttons and menus ask for, done once it's drawn.
#[derive(Clone, Debug, PartialEq)]
enum Act {
    AddTrack(Track),
    DeleteTrack(Track),
    AddKey(Track),
    Reveal,
    SaveAs,
}

/// What the tab shows of the level: its objects (Cameras first), the one selected, and the
/// clips and events of the chosen key's object.
#[derive(Default)]
struct Scene {
    /// Each object's name, and whether it's a Camera.
    objects: Vec<(String, bool)>,
    selected: Option<String>,
    clips: Vec<String>,
    events: Vec<String>,
}

/// The level's object called `name`, if there is one.
fn find(world: &mut World, name: &str) -> Option<Entity> {
    let mut objects = world.query_filtered::<(Entity, &Name), (With<LevelObject>, Without<EditorHidden>)>();
    objects.iter(world).find(|(_, n)| n.as_str() == name).map(|(e, _)| e)
}

/// The clips of the model of `object`: its own, else that of the first part of it with one.
fn clips_of(world: &World, object: Entity) -> Vec<String> {
    let mut look = vec![object];
    while let Some(at) = look.pop() {
        if let Some(library) = world.get::<AnimationLibrary>(at) {
            return library.clip_names();
        }
        if let Some(children) = world.get::<Children>(at) {
            look.extend(children.iter());
        }
    }
    Vec::new()
}

impl Scene {
    fn of(world: &mut World, object: Option<&str>) -> Self {
        let mut objects = world.query_filtered::<(&Name, &LevelObject), Without<EditorHidden>>();
        let is_camera = |object: &LevelObject| matches!(object.0, ObjectKind::Camera(_));
        let mut found: Vec<(String, bool)> = objects.iter(world).map(|(name, object)| (name.as_str().to_owned(), is_camera(object))).collect();
        found.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.to_lowercase().cmp(&b.0.to_lowercase())));
        found.dedup();
        let selected = world.resource::<EditorState>().selected.main();
        let selected = selected.filter(|e| world.get::<LevelObject>(*e).is_some()).and_then(|e| world.get::<Name>(e)).map(|name| name.as_str().to_owned());
        let of = object.and_then(|name| find(world, name));
        let clips = of.map(|e| clips_of(world, e)).unwrap_or_default();
        let events = of.map(|e| answered_by(world, e).into_iter().map(|event| event.name).collect()).unwrap_or_default();
        Self { objects: found, selected, clips, events }
    }
}

/// What a new key on `track` takes from the level and Assets.
fn defaults_for(world: &mut World, sequence: &Sequence, track: &Track) -> Defaults {
    let scene = Scene::of(world, track.object());
    let is_camera = |name: &str| scene.objects.iter().any(|(n, camera)| n == name && *camera);
    let first_camera = scene.objects.iter().find(|(_, camera)| *camera).map(|(name, _)| name.clone());
    let selected_camera = scene.selected.clone().filter(|name| is_camera(name));
    let sound = world.resource::<EditorState>().content.selected().filter(|path| kind_of(path) == ContentKind::Sound).map(str::to_owned);
    let transform = match track {
        Track::Bone(nth) => {
            let id = sequence.tracks.get(*nth).and_then(|track| track.target_id);
            let mut bones = world.query::<(&AnimationTarget, &Transform)>();
            bones.iter(world).find(|(target, _)| Some(target.id.0.as_u128()) == id).map(|(_, at)| *at)
        }
        _ => track.object().and_then(|name| find(world, name)).and_then(|e| world.get::<Transform>(e).copied()),
    };
    Defaults {
        camera: selected_camera.or(first_camera.filter(|_| sequence.camera_cuts.is_empty())),
        transform,
        clip: scene.clips.first().cloned(),
        event: scene.events.first().cloned(),
        sound,
    }
}

// ---------------------------------------------------------------------------
// Opening, writing, following
// ---------------------------------------------------------------------------

/// Opens the sequence at `path` in `assets/` in the tab. One that can't be read isn't, and
/// says why.
pub fn open(world: &mut World, path: &str) {
    open_in(world, &assets_root(), path);
}

pub(crate) fn open_in(world: &mut World, root: &Path, path: &str) {
    let_go(world, root);
    let sequence = match Sequence::load_ron(&root.join(path)) {
        Ok(sequence) => sequence,
        Err(why) => {
            world.resource_mut::<EditorState>().toasts.fail(format!("{path} can't be read: {why}"));
            return;
        }
    };
    let last = Some(sequence.clone());
    // What the one open before moved goes back first.
    nos_engine::anim::sequence::restore_state(world);
    let poses = world.get_resource::<ActiveSequence>().map_or(0, |active| active.poses);
    world.insert_resource(ActiveSequence { sequence, scrubbed: true, poses, ..default() });
    let state = &mut *world.resource_mut::<EditorState>();
    // Shown, it has the keys.
    state.level_has_keys();
    state.content.lose_keys();
    state.timeline = Timeline { file: Some(path.to_owned()), focused: true, last, ..default() };
    state.open_tab = Some(EditorTab::Timeline);
}

/// Writes what was changed and isn't written yet.
fn let_go(world: &mut World, root: &Path) {
    if world.get_resource::<EditorState>().is_none_or(|state| state.timeline.held.is_none()) {
        return; // (nothing to write: no copy of it is made)
    }
    let Some(mut active) = world.remove_resource::<ActiveSequence>() else { return };
    let state = &mut *world.resource_mut::<EditorState>();
    if let Err(why) = state.timeline.finish(&mut active.sequence, root) {
        state.toasts.fail(why);
    }
    state.timeline.last = Some(active.sequence.clone());
    world.insert_resource(active);
}

/// The tab isn't drawn: what was typed counts, and it hasn't the keys.
pub fn not_drawn(world: &mut World) {
    let_go(world, &assets_root());
    let timeline = &mut world.resource_mut::<EditorState>().into_inner().timeline;
    timeline.focused = false;
    timeline.drag = None;
    timeline.scrubbing = false;
}

/// The editor closes, or opens another level: what's typed and isn't written yet is kept.
pub fn keep_typed(world: &mut World) {
    let_go(world, &assets_root());
}

/// Makes a change to the sequence from outside its drawing (a menu, a key), as an undo
/// step called `label`, written once let go of.
fn change(world: &mut World, label: &'static str, edit: impl FnOnce(&mut Timeline, &mut Sequence, f32)) {
    let mut active = world.remove_resource::<ActiveSequence>().unwrap_or_default();
    let timeline = &mut world.resource_mut::<EditorState>().into_inner().timeline;
    let before = active.sequence.clone();
    edit(timeline, &mut active.sequence, active.time);
    if active.sequence != before {
        // (A drag going on was of keys as they were.)
        timeline.drag = None;
        sort_moves(&mut active.sequence, &mut timeline.chosen);
        timeline.held.get_or_insert(before);
        timeline.label.get_or_insert(label);
        active.scrubbed = true;
    }
    timeline.last = Some(active.sequence.clone());
    world.insert_resource(active);
}

/// Delete while the tab has the keys: the keys chosen, else the track chosen.
pub fn delete_chosen(world: &mut World) {
    let timeline = &world.resource::<EditorState>().timeline;
    if !timeline.chosen.is_empty() {
        change(world, "Delete Keys", |timeline, sequence, _| {
            delete_keys(sequence, &timeline.chosen);
            timeline.chosen.clear();
        });
    } else if let Some(track) = timeline.track.clone() {
        run(world, &assets_root(), Act::DeleteTrack(track));
    }
}

/// Undo or Redo, while the tab has the keys.
pub fn undo_or_redo(world: &mut World, redo: bool) {
    undo_or_redo_in(world, &assets_root(), redo);
}

pub(crate) fn undo_or_redo_in(world: &mut World, root: &Path, redo: bool) {
    let_go(world, root);
    let mut active = world.remove_resource::<ActiveSequence>().unwrap_or_default();
    let state = &mut *world.resource_mut::<EditorState>();
    let timeline = &mut state.timeline;
    let (from, to) = if redo { (&mut timeline.redo, &mut timeline.undo) } else { (&mut timeline.undo, &mut timeline.redo) };
    if let Some(step) = from.pop().filter(|_| timeline.focused) {
        to.push(Step { label: step.label, sequence: std::mem::replace(&mut active.sequence, step.sequence) });
        timeline.chosen.clear();
        timeline.drag = None;
        timeline.last = Some(active.sequence.clone());
        active.scrubbed = true;
        if let Err(why) = timeline.write(&active.sequence, root) {
            state.toasts.fail(why);
        }
    }
    world.insert_resource(active);
}

/// After a file or folder was moved or renamed in Assets: its own path, and the sounds it
/// plays (its file is corrected by Assets, `references`).
pub fn follow_move(world: &mut World, from: &str, to: &str) {
    let timeline = &mut world.resource_mut::<EditorState>().into_inner().timeline;
    if let Some(path) = timeline.file.as_deref().and_then(|file| after_move(file, from, to)) {
        timeline.file = Some(path);
    }
    retarget(world, from, to);
}

/// The sounds it plays at `from` (a file, or in a folder) at `to` instead: moved there, or
/// deleted with `to` put in their place. In what's shown, held and its undo steps.
pub fn retarget(world: &mut World, from: &str, to: &str) {
    let mut active = world.remove_resource::<ActiveSequence>().unwrap_or_default();
    let timeline = &mut world.resource_mut::<EditorState>().into_inner().timeline;
    let correct = |sequence: &mut Sequence| {
        for key in &mut sequence.sounds {
            if let Some(path) = after_move(&key.sound, from, to).filter(|_| !key.sound.is_empty()) {
                key.sound = path;
            }
        }
    };
    correct(&mut active.sequence);
    timeline.held.iter_mut().chain(timeline.undo.iter_mut().map(|step| &mut step.sequence)).for_each(correct);
    timeline.redo.iter_mut().for_each(|step| correct(&mut step.sequence));
    timeline.last = Some(active.sequence.clone());
    world.insert_resource(active);
}

/// Closes it if its file was deleted: `path`, or in the folder `path`.
pub fn close_deleted(world: &mut World, path: &str) {
    let timeline = &world.resource::<EditorState>().timeline;
    if timeline.file.as_deref().is_some_and(|file| is_in(file, path)) {
        let focused = timeline.focused;
        world.resource_mut::<EditorState>().timeline = Timeline { focused, ..default() };
        nos_engine::anim::sequence::restore_state(world);
        let poses = world.get_resource::<ActiveSequence>().map_or(0, |active| active.poses);
        world.insert_resource(ActiveSequence { poses, ..default() });
        let sequence = world.resource::<ActiveSequence>().sequence.clone();
        world.resource_mut::<EditorState>().timeline.last = Some(sequence);
    }
}

/// The tab was closed: what the sequence moved goes back (Unreal's Restore State as
/// Sequencer closes), and it stops playing. Opened again, a scrub moves them again.
pub fn closed(world: &mut World) {
    // (Looked at first: called each frame it's closed, it changes nothing then.)
    if let Some(mut active) = world.get_resource_mut::<ActiveSequence>().filter(|active| active.playing) {
        active.playing = false;
    }
    nos_engine::anim::sequence::restore_state(world);
    // The viewport's own view too, if it looked through a cut.
    crate::timeline_view::put_back(world);
}

/// Play starts: the game starts with the level as it is, without the sequence's moves.
pub fn as_play_starts(world: &mut World) {
    closed(world);
}

/// For screenshots: the playhead at `time` (`--timeline-time 1.5`), and the key chosen
/// (`--timeline-choose "Camera Cuts,1"`: that track's second key; an object's track by
/// its name and the track's, `"Lamp/Events,0"`).
pub fn set_up(world: &mut World, time: Option<f32>, choose: Option<&str>) {
    let mut active = world.resource_mut::<ActiveSequence>();
    if let Some(time) = time {
        active.time = time.clamp(0.0, active.sequence.length.max(0.0));
        active.scrubbed = true;
    }
    let Some((name, nth)) = choose.and_then(|choose| choose.rsplit_once(',')) else { return };
    let nth: usize = nth.trim().parse().unwrap_or(0);
    let sequence = active.sequence.clone();
    let timeline = &mut world.resource_mut::<EditorState>().into_inner().timeline;
    let (object, track) = name.trim().split_once('/').map_or((None, name.trim()), |(object, track)| (Some(object), track));
    let found = rows(&sequence, &timeline.added).into_iter().find(|row| {
        row.name(&sequence) == track && object.is_none_or(|object| row.is_under() && row.object() == Some(object))
    });
    if let Some(row) = found {
        timeline.chosen = keys_of(&sequence, &row).get(nth).copied().into_iter().collect();
        timeline.track = Some(row);
    }
}

// ---------------------------------------------------------------------------
// The tab
// ---------------------------------------------------------------------------

/// The Timeline tab.
pub fn timeline_tab(ui: &mut egui::Ui, world: &mut World) {
    tab_in(ui, world, &assets_root());
}

pub(crate) fn tab_in(ui: &mut egui::Ui, world: &mut World, root: &Path) {
    property_menu::start_frame_of(ui.ctx(), PANEL, || world.get_resource_mut::<bevy_egui::EguiClipboard>()?.get_text());
    let mut timeline = std::mem::take(&mut world.resource_mut::<EditorState>().timeline);
    crate::data_assets::take_focus(ui, &mut timeline.focused);
    let mut active = world.remove_resource::<ActiveSequence>().unwrap_or_default();
    timeline.follow(&active.sequence);
    let key_object = timeline.chosen.first().and_then(|key| track_of(&active.sequence, *key)).and_then(|track| track.object().map(str::to_owned));
    let scene = Scene::of(world, key_object.as_deref());
    let before = active.sequence.clone();
    let mut queue = CommandQueue::default();
    let mut act = own_keys(ui, &mut timeline, &mut active);
    act = bar(ui, &timeline, &mut active, &scene).or(act);
    let side = egui::SidePanel::right("timeline_side").default_width(SIDE).width_range(220.0..=560.0);
    side.frame(egui::Frame::NONE.inner_margin(egui::Margin { left: 8, ..egui::Margin::ZERO })).show_inside(ui, |ui| {
        settings(ui, &mut timeline, &mut active.sequence, &scene, world, &mut queue);
    });
    let mut look_through = world.get_resource::<crate::timeline_view::TimelineView>().is_none_or(|view| view.look_through);
    let looked_through = look_through;
    egui::CentralPanel::default().frame(egui::Frame::NONE).show_inside(ui, |ui| {
        act = lanes(ui, &mut timeline, &mut active, &mut look_through).or(act.take());
    });
    if look_through != looked_through {
        if let Some(mut view) = world.get_resource_mut::<crate::timeline_view::TimelineView>() {
            view.look_through = look_through;
        }
    }
    if active.sequence != before {
        // A Move key's time typed: its track in order again (a drag sorts it once let go of).
        if timeline.drag.is_none() {
            sort_moves(&mut active.sequence, &mut timeline.chosen);
        }
        timeline.held.get_or_insert(before);
        active.scrubbed = true;
    }
    if active.playing {
        ui.ctx().request_repaint();
    }
    // Once it's let go of.
    let busy = crate::import_settings::is_dragging_in(ui) || crate::import_settings::is_typing_in(ui) || ui.input(|i| i.pointer.any_down());
    let failed = if busy { None } else { timeline.finish(&mut active.sequence, root).err() };
    timeline.last = Some(active.sequence.clone());
    world.insert_resource(active);
    world.resource_mut::<EditorState>().timeline = timeline;
    queue.apply(world);
    if let Some(why) = failed {
        world.resource_mut::<EditorState>().toasts.fail(why);
    }
    if let Some(act) = act {
        run(world, root, act);
    }
    if let Some(failed) = property_menu::end_frame(ui.ctx()) {
        world.resource_mut::<EditorState>().toasts.fail(failed);
    }
}

/// Does what a button or menu asked for.
fn run(world: &mut World, root: &Path, act: Act) {
    match act {
        Act::AddTrack(track) => change(world, "Add Track", |timeline, sequence, _| {
            add_track(sequence, &mut timeline.added, track.clone());
            timeline.track = Some(match track {
                Track::Object(name) => Track::Move(name),
                track => track,
            });
        }),
        Act::DeleteTrack(track) => change(world, "Delete Track", |timeline, sequence, _| {
            delete_track(sequence, &mut timeline.added, &track);
            timeline.chosen.clear();
            timeline.track = None;
        }),
        Act::AddKey(track) => {
            let sequence = world.resource::<ActiveSequence>().sequence.clone();
            let defaults = defaults_for(world, &sequence, &track);
            change(world, "Add Key", |timeline, sequence, time| {
                if let Some(key) = add_key(sequence, &track, time, &defaults) {
                    timeline.chosen = vec![key];
                }
                timeline.track = Some(track);
            });
        }
        Act::Reveal => {
            let state = &mut *world.resource_mut::<EditorState>();
            if let Some(file) = state.timeline.file.clone() {
                state.content.reveal(&file);
            }
        }
        Act::SaveAs => save_as(world, root),
    }
}

/// Writes a sequence with no file yet (a clip baked) in the folder open in Assets, under
/// its name, or the next that's free; from then on it's that file's.
fn save_as(world: &mut World, root: &Path) {
    let sequence = world.resource::<ActiveSequence>().sequence.clone();
    let state = &mut *world.resource_mut::<EditorState>();
    let folder = state.content.open_folder();
    let folder = if is_fixed(folder) { "" } else { folder };
    let name: String = sequence.name.chars().filter(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | ' ')).collect();
    let name = if name.trim().is_empty() { "New Sequence".to_owned() } else { name };
    let first = join(folder, &format!("{name}.{SEQUENCE_EXTENSION}"));
    let taken = |path: &str| root.join(path).exists();
    let path = if taken(&first) { copy_name(&first, taken) } else { first };
    match sequence.save_ron(&root.join(&path)) {
        Ok(()) => {
            state.timeline.file = Some(path.clone());
            state.content.reveal(&path);
            state.toasts.info(format!("Saved {path}"));
        }
        Err(why) => drop(state.toasts.fail(format!("Couldn't write {path}: {why}"))),
    }
}

/// Its own keys, while it has them and nothing is typed: Space plays or pauses, Enter adds
/// a key on the chosen track. (Delete, Undo and Redo come through the editor's shortcuts.)
fn own_keys(ui: &mut egui::Ui, timeline: &mut Timeline, active: &mut ActiveSequence) -> Option<Act> {
    if !timeline.focused || ui.ctx().wants_keyboard_input() {
        return None;
    }
    if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Space)) {
        play_or_pause(active);
    }
    let enter = ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
    timeline.track.clone().filter(|track| enter && !matches!(track, Track::Object(_))).map(Act::AddKey)
}

fn play_or_pause(active: &mut ActiveSequence) {
    if !active.playing && active.time >= active.sequence.length && !active.looping {
        active.time = 0.0;
    }
    active.playing ^= true;
}

/// The bar at its top: + Track, the transport, the playhead's time, its file.
fn bar(ui: &mut egui::Ui, timeline: &Timeline, active: &mut ActiveSequence, scene: &Scene) -> Option<Act> {
    let mut act = None;
    ui.add_space(2.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 3.0;
        let add = ui.menu_button(format!("{}  Track", icons::PLUS), |ui| {
            theme::menu_style(ui.style_mut());
            ui.set_min_width(210.0);
            act = track_menu(ui, timeline, &active.sequence, scene);
        });
        add.response.on_hover_text("Add a track: camera cuts, subtitle lines, sounds, or an object of the level to move, animate, play sounds on or send events to");
        ui.separator();
        let button = |ui: &mut egui::Ui, icon: &str, on: bool, hint: &str| theme::toggle(ui, on, egui::RichText::new(icon).size(15.0), hint).clicked();
        if button(ui, icons::SKIP_BACK, false, "To the start") {
            (active.time, active.scrubbed) = (0.0, true);
        }
        let (icon, hint) = if active.playing { (icons::PAUSE, "Pause (Space)") } else { (icons::PLAY, "Play from the playhead (Space)") };
        if button(ui, icon, active.playing, hint) {
            play_or_pause(active);
        }
        if button(ui, icons::STOP, false, "Stop, back to the start") {
            (active.playing, active.time, active.scrubbed) = (false, 0.0, true);
        }
        if button(ui, icons::SKIP_FORWARD, false, "To the end") {
            (active.playing, active.time, active.scrubbed) = (false, active.sequence.length.max(0.0), true);
        }
        if button(ui, icons::REPEAT, active.looping, "Loop: play round again from the start") {
            active.looping ^= true;
        }
        ui.separator();
        let fps = active.sequence.fps.max(1.0);
        let length = active.sequence.length.max(0.0);
        let time = ui.add(number(ui, &mut active.time, 1.0 / fps as f64, 0.0..=length, " s"));
        if time.on_hover_text("Where the playhead is, in seconds from the start").changed() {
            active.scrubbed = true;
        }
        let frame = (active.time * fps).round() as i64;
        ui.label(egui::RichText::new(format!("frame {frame}  ·  of {}", seconds_text(length))).color(theme::TEXT_DIM));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            match &timeline.file {
                Some(file) => {
                    if theme::icon_button(ui, icons::MAGNIFYING_GLASS, "Show in Assets").clicked() {
                        act = Some(Act::Reveal);
                    }
                    ui.add(egui::Label::new(egui::RichText::new(file).size(11.5).color(theme::TEXT_DIM)).truncate());
                }
                None => {
                    let hint = "Write it as a sequence file in the folder open in Assets";
                    if ui.button(format!("{}  Save As", icons::FLOPPY_DISK)).on_hover_text(hint).clicked() {
                        act = Some(Act::SaveAs);
                    }
                    ui.label(egui::RichText::new(format!("{}  not saved", active.sequence.name)).color(theme::WARNING));
                }
            }
        });
    });
    ui.add_space(2.0);
    act
}

/// + Track's menu: Camera Cuts, Subtitles, Sounds, the object selected in the level, any
/// object of the level.
fn track_menu(ui: &mut egui::Ui, timeline: &Timeline, sequence: &Sequence, scene: &Scene) -> Option<Act> {
    let mut act = None;
    let shown = rows(sequence, &timeline.added);
    theme::menu_heading(ui, "TRACKS");
    for track in [Track::CameraCuts, Track::Subtitles, Track::Sounds] {
        let there = shown.contains(&track);
        if theme::menu_line(ui, track.icon(), &track.name(sequence), "", !there, "It has one").on_hover_text(track.hint()).clicked() {
            act = Some(Act::AddTrack(track));
        }
    }
    theme::menu_heading(ui, "OBJECT");
    let has = |name: &str| shown.contains(&Track::Object(name.to_owned()));
    match &scene.selected {
        Some(name) => {
            let line = format!("Selected: {name}");
            if theme::menu_line(ui, icons::CUBE, &line, "", !has(name), "It has it").on_hover_text("The object selected in the level, with its Move track").clicked() {
                act = Some(Act::AddTrack(Track::Object(name.clone())));
            }
        }
        None => drop(theme::menu_line(ui, icons::CUBE, "Selected", "", false, "Select an object in the level first")),
    }
    theme::submenu(ui, icons::LIST, "Object", |ui| {
        theme::menu_style(ui.style_mut());
        egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
            if scene.objects.is_empty() {
                ui.weak("The level has no objects");
            }
            for (name, camera) in &scene.objects {
                let icon = if *camera { icons::VIDEO_CAMERA } else { icons::CUBE };
                if theme::menu_line(ui, icon, name, "", !has(name), "It has it").clicked() {
                    act = Some(Act::AddTrack(Track::Object(name.clone())));
                }
            }
        });
    });
    act
}

/// An object's + menu: its tracks that it hasn't yet.
fn object_menu(ui: &mut egui::Ui, object: &str, shown: &[Track], sequence: &Sequence) -> Option<Act> {
    let mut act = None;
    theme::menu_style(ui.style_mut());
    ui.set_min_width(170.0);
    let tracks = [Track::Move(object.into()), Track::Animation(object.into()), Track::ObjectSounds(object.into()), Track::Events(object.into())];
    for track in tracks {
        let there = shown.contains(&track);
        if theme::menu_line(ui, track.icon(), &track.name(sequence), "", !there, "It has one").on_hover_text(track.hint()).clicked() {
            act = Some(Act::AddTrack(track));
        }
    }
    act
}

/// `seconds` as the ruler writes it: `2s`, `0.25s`.
fn seconds_text(seconds: f32) -> String {
    let text = format!("{seconds:.2}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    format!("{text} s")
}

/// The ruler with the playhead, then the tracks: their names on the left, their keys
/// along the timeline on the right.
fn lanes(ui: &mut egui::Ui, timeline: &mut Timeline, active: &mut ActiveSequence, look_through: &mut bool) -> Option<Act> {
    let mut act = None;
    let area = ui.available_rect_before_wrap();
    let names = NAMES.min(area.width() * 0.45);
    let left = area.left() + names + EDGE;
    let width = (area.right() - EDGE - SCROLL_BAR - left).max(20.0);
    let length = active.sequence.length.max(0.01);
    let fps = active.sequence.fps.max(1.0);
    let x_of = move |t: f32| left + t / length * width;
    let time_at = move |x: f32| snap((x - left) / width * length, fps).clamp(0.0, length);
    let (pressed, down, pointer, modifiers) = ui.input(|i| (i.pointer.primary_pressed(), i.pointer.primary_down(), i.pointer.interact_pos(), i.modifiers));
    let here = |ui: &egui::Ui, rect: egui::Rect| pointer.is_some_and(|at| rect.contains(at) && ui.ctx().layer_id_at(at) == Some(ui.layer_id()));

    // The ruler: seconds, the playhead's handle; dragged on, it moves the playhead.
    let (ruler, _) = ui.allocate_exact_size(egui::vec2(area.width(), RULER), egui::Sense::hover());
    let ruler_response = ui.interact(ruler.with_min_x(left - EDGE), ui.id().with("ruler"), egui::Sense::click_and_drag());
    let painter = ui.painter_at(ruler);
    painter.rect_filled(ruler, 0.0, theme::BG_BAR);
    let step = [1.0 / fps, 0.05, 0.1, 0.25, 0.5, 1.0, 2.0, 5.0, 10.0, 15.0, 30.0, 60.0, 120.0, 300.0]
        .into_iter()
        .find(|step| step * width / length >= 64.0)
        .unwrap_or(600.0);
    let ticks = (length / step).floor() as i32;
    for nth in 0..=ticks {
        let x = x_of(nth as f32 * step);
        painter.line_segment([egui::pos2(x, ruler.bottom() - 8.0), egui::pos2(x, ruler.bottom())], egui::Stroke::new(1.0_f32, theme::TEXT_DIM));
        painter.text(egui::pos2(x + 3.0, ruler.top() + 3.0), egui::Align2::LEFT_TOP, seconds_text(nth as f32 * step), egui::FontId::monospace(10.0), theme::TEXT_DIM);
        for minor in 1..5 {
            let x = x_of((nth as f32 + minor as f32 / 5.0) * step);
            if x <= x_of(length) {
                painter.line_segment([egui::pos2(x, ruler.bottom() - 4.0), egui::pos2(x, ruler.bottom())], egui::Stroke::new(1.0_f32, theme::BG_HOVER));
            }
        }
    }
    let end = x_of(length);
    painter.line_segment([egui::pos2(end, ruler.top()), egui::pos2(end, ruler.bottom())], egui::Stroke::new(1.0_f32, theme::STOP.gamma_multiply(0.7)));
    // Its file's name, as Assets shows it (a baked clip's own name till it has one).
    let shown = timeline.file.as_deref().map_or_else(|| active.sequence.name.clone(), |file| crate::content::shown_name(file, Some(ContentKind::Sequence)));
    let name = format!("{}  {shown}", icons::FILM_STRIP);
    painter.text(egui::pos2(ruler.left() + 6.0, ruler.center().y), egui::Align2::LEFT_CENTER, name, egui::FontId::proportional(12.0), theme::TEXT);
    if pressed && here(ui, ruler_response.rect) {
        timeline.scrubbing = true;
    }
    if timeline.scrubbing {
        match pointer.filter(|_| down) {
            Some(at) => {
                active.time = time_at(at.x);
                (active.playing, active.scrubbed) = (false, true);
            }
            None => timeline.scrubbing = false,
        }
    }
    let playhead = x_of(active.time.clamp(0.0, length));
    let handle = [egui::pos2(playhead - 5.0, ruler.bottom() - 9.0), egui::pos2(playhead + 5.0, ruler.bottom() - 9.0), egui::pos2(playhead, ruler.bottom())];
    painter.add(egui::Shape::convex_polygon(handle.to_vec(), theme::PLAYHEAD, egui::Stroke::NONE));
    ruler_response.on_hover_text("Drag to move the playhead");

    // The tracks.
    let rows = rows(&active.sequence, &timeline.added);
    let sequence = active.sequence.clone();
    let mut hits: Vec<(Key, egui::Rect)> = Vec::new();
    let mut row_at: Vec<(Track, egui::Rect)> = Vec::new();
    egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        if rows.is_empty() {
            ui.add_space(24.0);
            ui.vertical_centered(|ui| ui.weak("No tracks yet. Add one with + Track: Camera Cuts, Subtitles, Sounds, or an object of the level."));
            return;
        }
        let top = ui.cursor().top();
        // (What's scrolled out of sight can't be pressed.)
        let seen = ui.clip_rect();
        for (nth, track) in rows.iter().enumerate() {
            let (row, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), ROW), egui::Sense::hover());
            let name_rect = row.with_max_x(row.left() + names);
            let lane = row.with_min_x(left - EDGE).with_max_x(left + width + EDGE);
            row_at.push((track.clone(), lane.intersect(seen)));
            let painter = ui.painter_at(row);
            let chosen = timeline.track.as_ref() == Some(track);
            let heading = matches!(track, Track::Object(_));
            let fill = match () {
                _ if chosen => theme::SELECTED,
                _ if heading => theme::BG_SECTION,
                _ if nth % 2 == 1 => theme::BG_PANEL,
                _ => theme::BG_BAR,
            };
            painter.rect_filled(name_rect, 0.0, fill);
            painter.rect_filled(lane, 0.0, if heading { theme::BG_SECTION } else if nth % 2 == 1 { theme::BG_PANEL } else { theme::BG_BAR });
            // Its name: a click chooses it; its menu adds a key or deletes it.
            let response = ui.interact(name_rect, ui.id().with(("track", nth)), egui::Sense::click()).on_hover_text(track.hint());
            if response.clicked() {
                timeline.track = Some(track.clone());
            }
            response.context_menu(|ui| {
                theme::menu_style(ui.style_mut());
                ui.set_min_width(170.0);
                if !heading && theme::menu_row(ui, icons::DIAMOND, "Add Key", "Enter", true).clicked() {
                    act = Some(Act::AddKey(track.clone()));
                }
                if theme::menu_row(ui, icons::TRASH, "Delete Track", "Delete", true).clicked() {
                    act = Some(Act::DeleteTrack(track.clone()));
                }
            });
            let indent = if track.is_under() { theme::INDENT + 4.0 } else { 6.0 };
            let at = egui::pos2(name_rect.left() + indent, row.center().y);
            painter.text(at, egui::Align2::LEFT_CENTER, track.icon(), egui::FontId::proportional(13.0), track.colour());
            let font = if heading { theme::bold(12.5) } else { egui::FontId::proportional(12.5) };
            painter.text(at + egui::vec2(20.0, 0.0), egui::Align2::LEFT_CENTER, track.name(&sequence), font, theme::TEXT);
            // Its button on the right: an object's + menu, a track's key at the playhead.
            let button = egui::Rect::from_min_size(egui::pos2(name_rect.right() - 26.0, row.top() + 1.0), egui::vec2(22.0, ROW - 2.0));
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(button).layout(egui::Layout::right_to_left(egui::Align::Center)));
            match track {
                Track::Object(object) => {
                    let menu = child.menu_button(icons::PLUS, |ui| object_menu(ui, object, &rows, &sequence));
                    if let Some(Some(chosen)) = menu.inner {
                        act = Some(chosen);
                    }
                    menu.response.on_hover_text(format!("Add a track for {object}: Move, Animation, Sound, Events"));
                }
                _ => {
                    let key = egui::Button::new(egui::RichText::new(icons::DIAMOND).size(12.0).color(track.colour())).frame(false);
                    if child.add(key).on_hover_text(shortcuts_hint("Add a key at the playhead", "Enter")).clicked() {
                        act = Some(Act::AddKey(track.clone()));
                    }
                }
            }
            // The Camera Cuts' eye: the viewport looks through them (Unreal: Lock Viewport to Camera Cuts).
            if *track == Track::CameraCuts {
                let eye = button.translate(egui::vec2(-24.0, 0.0));
                let mut child = ui.new_child(egui::UiBuilder::new().max_rect(eye).layout(egui::Layout::right_to_left(egui::Align::Center)));
                let (icon, colour) = if *look_through { (icons::EYE, theme::ACCENT) } else { (icons::EYE_SLASH, theme::TEXT_DIM) };
                let hint = if *look_through {
                    "The viewport looks through the cut at the playhead. Click for its own view"
                } else {
                    "Look through the cut at the playhead in the viewport"
                };
                if child.add(egui::Button::new(egui::RichText::new(icon).size(13.0).color(colour)).frame(false)).on_hover_text(hint).clicked() {
                    *look_through ^= true;
                }
            }
            // Its keys.
            let keys = keys_of(&sequence, track);
            let ends = ends(&sequence, track, &keys);
            let painter = ui.painter_at(lane);
            for (key, end) in keys.iter().zip(ends) {
                let Some(time) = time_of(&sequence, *key) else { continue };
                let chosen = timeline.chosen.contains(key);
                let hit = draw_key(&painter, &sequence, *key, track, (x_of(time), end.map(x_of)), row, chosen);
                hits.push((*key, hit.intersect(seen)));
            }
        }
        // The playhead over the tracks.
        let bottom = ui.cursor().top();
        let clip = ui.clip_rect();
        ui.painter().with_clip_rect(clip).line_segment([egui::pos2(playhead, top), egui::pos2(playhead, bottom)], egui::Stroke::new(1.5_f32, theme::PLAYHEAD));
    });

    // Keys chosen with a click (Ctrl or Shift: one more, or one less), dragged along.
    let add = modifiers.ctrl || modifiers.shift || modifiers.command;
    let over_lanes = row_at.iter().find(|(_, lane)| here(ui, *lane)).map(|(track, _)| track.clone());
    if pressed && !timeline.scrubbing {
        if let (Some(row), Some(at)) = (over_lanes, pointer) {
            match hits.iter().rev().find(|(_, rect)| rect.contains(at)).map(|(key, _)| *key) {
                Some(key) => {
                    let was = timeline.chosen.contains(&key);
                    match (add, was) {
                        (true, true) => timeline.chosen.retain(|k| *k != key),
                        (true, false) => timeline.chosen.push(key),
                        (false, true) => {}
                        (false, false) => timeline.chosen = vec![key],
                    }
                    timeline.track = track_of(&sequence, key);
                    if timeline.chosen.contains(&key) {
                        let keys = timeline.chosen.iter().filter_map(|k| Some((*k, time_of(&sequence, *k)?))).collect();
                        timeline.drag = Some(Drag { from: at.x, keys });
                    }
                }
                None => {
                    if !add {
                        timeline.chosen.clear();
                    }
                    timeline.track = Some(row);
                }
            }
        }
    }
    if let Some(drag) = timeline.drag.clone() {
        match pointer.filter(|_| down) {
            // (Not before it's moved: a click alone puts nothing on another frame.)
            Some(at) if (at.x - drag.from).abs() >= 1.0 || active.sequence != sequence => {
                let by = (at.x - drag.from) / width * length;
                move_keys(&mut active.sequence, &drag.keys, by);
                if active.sequence != sequence {
                    timeline.label.get_or_insert("Move Keys");
                }
            }
            Some(_) => {}
            None => {
                timeline.drag = None;
                sort_moves(&mut active.sequence, &mut timeline.chosen);
            }
        }
    }
    act
}

fn shortcuts_hint(tip: &str, keys: &str) -> String {
    format!("{tip} ({keys})")
}

/// Draws `key` of `track` in its `row` at `x` (to `end`, where it's a section): a
/// diamond, a section with what it plays, or a chip with its name. Gives where a click
/// grabs it.
fn draw_key(painter: &egui::Painter, sequence: &Sequence, key: Key, track: &Track, (x, end): (f32, Option<f32>), row: egui::Rect, chosen: bool) -> egui::Rect {
    let colour = track.colour();
    let middle = row.center().y;
    let stroke = if chosen { egui::Stroke::new(1.5_f32, egui::Color32::WHITE) } else { egui::Stroke::new(1.0_f32, colour.gamma_multiply(0.8)) };
    let label = |text: &str| -> String {
        if text.is_empty() { "None".into() } else { text.replace('\n', " ") }
    };
    let section = |text: String, blend: f32, end: f32| {
        let bar = egui::Rect::from_min_max(egui::pos2(x, row.top() + 3.0), egui::pos2(end.max(x + 10.0), row.bottom() - 3.0));
        painter.rect(bar, 3.0, colour.gamma_multiply(if chosen { 0.55 } else { 0.32 }), stroke, egui::StrokeKind::Inside);
        if blend > 0.0 {
            let ramp = [egui::pos2(x, bar.bottom()), egui::pos2((x + blend).min(bar.right()), bar.top()), egui::pos2(x, bar.top())];
            painter.add(egui::Shape::convex_polygon(ramp.to_vec(), colour.gamma_multiply(0.6), egui::Stroke::NONE));
        }
        painter.with_clip_rect(bar.shrink(2.0).intersect(painter.clip_rect())).text(
            egui::pos2(x + 6.0 + blend.min(bar.width() / 2.0), middle),
            egui::Align2::LEFT_CENTER,
            text,
            egui::FontId::proportional(11.5),
            theme::TEXT,
        );
        bar.expand2(egui::vec2(GRAB / 2.0, 0.0))
    };
    match key {
        Key::Cut(nth) => {
            let Some(cut) = sequence.camera_cuts.get(nth) else { return egui::Rect::NOTHING };
            let end = end.unwrap_or(x + 40.0);
            let blend = if cut.blend > 0.0 { (cut.blend / sequence.length.max(0.01)) * row_width(painter) } else { 0.0 };
            section(format!("{}  {}", icons::VIDEO_CAMERA, label(&cut.camera)), blend, end)
        }
        Key::Animation(nth) => {
            let Some(clip) = sequence.animations.get(nth) else { return egui::Rect::NOTHING };
            let end = end.unwrap_or(x + 40.0);
            let blend = if clip.blend > 0.0 { (clip.blend / sequence.length.max(0.01)) * row_width(painter) } else { 0.0 };
            let looped = if clip.looping { format!("  {}", icons::REPEAT) } else { String::new() };
            section(format!("{}{looped}", label(&clip.clip)), blend, end)
        }
        Key::Subtitle(nth) => {
            let Some(line) = sequence.subtitles.get(nth) else { return egui::Rect::NOTHING };
            section(format!("\u{201c}{}\u{201d}", label(&line.text)), 0.0, end.unwrap_or(x + 40.0))
        }
        Key::Sound(nth) => {
            let Some(sound) = sequence.sounds.get(nth) else { return egui::Rect::NOTHING };
            let name = crate::content::file_name(&sound.sound);
            let text = format!("{}  {}", icons::SPEAKER_HIGH, label(name));
            let width = painter.layout_no_wrap(text.clone(), egui::FontId::proportional(11.5), theme::TEXT).size().x + 14.0;
            section(text, 0.0, x + width.max(40.0))
        }
        Key::Event(nth) => {
            let Some(event) = sequence.events.get(nth) else { return egui::Rect::NOTHING };
            let shape = diamond(painter, x, middle, colour, chosen);
            let text = painter.text(egui::pos2(x + 9.0, middle), egui::Align2::LEFT_CENTER, label(&event.event), egui::FontId::proportional(11.5), theme::TEXT);
            shape.union(text)
        }
        Key::Move(_, _) => diamond(painter, x, middle, colour, chosen),
    }
}

/// How wide the timeline is, from the painter's clip (its lane), less its edges.
fn row_width(painter: &egui::Painter) -> f32 {
    (painter.clip_rect().width() - 2.0 * EDGE).max(1.0)
}

/// A key's diamond at `x`, `y`; gives where a click grabs it.
fn diamond(painter: &egui::Painter, x: f32, y: f32, colour: egui::Color32, chosen: bool) -> egui::Rect {
    let r = 5.0;
    let points = vec![egui::pos2(x, y - r), egui::pos2(x + r, y), egui::pos2(x, y + r), egui::pos2(x - r, y)];
    let (fill, stroke) = if chosen { (theme::ACCENT_LIGHT, egui::Stroke::new(1.5_f32, egui::Color32::WHITE)) } else { (colour, egui::Stroke::new(1.0_f32, theme::BG_DARKEST)) };
    painter.add(egui::Shape::convex_polygon(points, fill, stroke));
    egui::Rect::from_center_size(egui::pos2(x, y), egui::vec2(GRAB * 2.0, ROW))
}

/// The side: the chosen key's settings (Key) and the sequence's own (Sequence), as
/// Properties shows an object's.
fn settings(ui: &mut egui::Ui, timeline: &mut Timeline, sequence: &mut Sequence, scene: &Scene, world: &mut World, queue: &mut CommandQueue) {
    let mut options = world.get_resource_or_init::<DetailsViewOptions>().clone();
    let content = &mut world.resource_mut::<EditorState>().into_inner().content;
    let sounds = content.sounds();
    let mut files = Files::assets(content);
    let in_browser = content.selected().map(str::to_owned);
    let mut thumbs = world.remove_resource::<Thumbnails>();
    let pictures = thumbs.as_mut().zip(world.get_resource::<Assets<Image>>());
    files.library = Library::new(in_browser, pictures);
    let groups = world.get_resource::<ProjectSettings>().map(|p| p.sound.clone()).unwrap_or_default();
    let mut commands = Commands::new(queue, world);
    let chosen = timeline.chosen.clone();
    let mut search = std::mem::take(&mut timeline.search);
    let mut sequence_changed = false;
    details::settings(ui, PANEL, &mut search, &mut options, &files, &mut |panel: &mut Panel| {
        key_section(panel, &chosen, sequence, scene, (&sounds, &groups), &mut commands);
        let before = (sequence.length, sequence.fps, sequence.blend_out);
        sequence_section(panel, sequence);
        sequence_changed |= before != (sequence.length, sequence.fps, sequence.blend_out);
        false
    });
    if sequence_changed {
        timeline.label.get_or_insert("Change Sequence");
    }
    timeline.search = search;
    drop(files);
    if let Some(thumbs) = thumbs {
        world.insert_resource(thumbs);
    }
    world.get_resource_or_init::<DetailsViewOptions>().set_if_neq(options);
}

/// A row with no default to go back to.
fn row<T: Clone + PartialEq + serde::Serialize + serde::de::DeserializeOwned>(ui: &mut egui::Ui, label: &str, hint: &str, value: &mut T, widget: impl FnOnce(&mut egui::Ui, &mut T)) {
    let name = |ui: &mut egui::Ui| drop(ui.label(label).on_hover_text(hint));
    details::field_row(ui, label, hint, name, value, None, widget);
}

/// A dropdown choosing one of `names` (`none` shown for ""), or typed where there are none.
fn choice(ui: &mut egui::Ui, id: &str, chosen: &mut String, names: &[(String, &'static str)], none: &str) {
    if names.is_empty() {
        ui.add(egui::TextEdit::singleline(chosen).desired_width(160.0).hint_text(none));
        return;
    }
    let shown = if chosen.is_empty() { none.to_owned() } else { chosen.clone() };
    egui::ComboBox::from_id_salt(id).width(170.0).selected_text(shown).height(320.0).show_ui(ui, |ui| {
        if !names.iter().any(|(name, _)| name == chosen) && !chosen.is_empty() {
            let kept = chosen.clone();
            ui.radio_value(chosen, kept.clone(), format!("{kept} (not in the level)"));
        }
        for (name, icon) in names {
            ui.radio_value(chosen, name.clone(), format!("{icon}  {name}"));
        }
    });
}

/// The chosen key's settings: when, and what it does.
fn key_section(panel: &mut Panel, chosen: &[Key], sequence: &mut Sequence, scene: &Scene, (sounds, groups): (&[String], &ProjectSound), commands: &mut Commands) {
    panel.section("Key", "key time camera clip sound subtitle line event blend loop volume group", |ui, files| {
        let key = match chosen {
            [] => return drop(ui.weak("Click a key on the timeline to see its settings here.")),
            [key] => *key,
            many => return drop(ui.label(format!("{} keys chosen. Drag one to move them all, Delete deletes them.", many.len()))),
        };
        let length = sequence.length.max(0.0);
        let fps = sequence.fps.max(1.0) as f64;
        details::grid(ui, "timeline key", |ui| {
            if let Some(time) = time_mut(sequence, key) {
                row(ui, "Time", "Seconds from the sequence's start", time, |ui, t| drop(ui.add(number(ui, t, 1.0 / fps, 0.0..=length, " s"))));
            }
            let objects: Vec<(String, &'static str)> = scene.objects.iter().map(|(name, camera)| (name.clone(), if *camera { icons::VIDEO_CAMERA } else { icons::CUBE })).collect();
            let blend = |ui: &mut egui::Ui, label: &str, hint: &str, value: &mut f32| {
                details::field(ui, label, hint, value, &0.0, |ui, v| drop(ui.add(number(ui, v, 0.01, 0.0..=60.0, " s"))));
            };
            match key {
                Key::Cut(nth) => {
                    let Some(cut) = sequence.camera_cuts.get_mut(nth) else { return };
                    row(ui, "Camera", "What the player sees through: a Camera with its field of view and Letterbox, or any object as it faces", &mut cut.camera, |ui, v| choice(ui, "timeline camera", v, &objects, "None"));
                    blend(ui, "Blend", "Seconds the view takes to go over from the one before (0: a cut)", &mut cut.blend);
                }
                Key::Animation(nth) => {
                    let Some(clip) = sequence.animations.get_mut(nth) else { return };
                    let clips: Vec<(String, &'static str)> = scene.clips.iter().map(|clip| (clip.clone(), icons::PERSON_SIMPLE_WALK)).collect();
                    row(ui, "Clip", "The clip of the object's model it plays from here", &mut clip.clip, |ui, v| choice(ui, "timeline clip", v, &clips, "Clip name"));
                    details::field(ui, "Loop", "Round again at its end, else held there", &mut clip.looping, &false, |ui, v| drop(ui.checkbox(v, "")));
                    blend(ui, "Blend", "Seconds it takes to blend in from what the model played", &mut clip.blend);
                }
                Key::Sound(nth) => {
                    let Some(sound) = sequence.sounds.get_mut(nth) else { return };
                    row(ui, "Sound", "A sound, or a folder of them (one at random); one with subtitle lines tells them as it plays", &mut sound.sound, |ui, v| {
                        crate::sound_ui::sound_picker(ui, "timeline", v, sounds, &files.library, commands);
                    });
                    details::field(ui, "Volume", "Times its own", &mut sound.volume, &1.0, |ui, v| drop(ui.add(number(ui, v, 0.01, 0.0..=4.0, ""))));
                    let hint = "Its sound group (Project Settings > Sound)";
                    details::field(ui, "Group", hint, &mut sound.group, &String::new(), |ui, group| crate::project_sound::group_list(ui, group, groups));
                }
                Key::Subtitle(nth) => {
                    let Some(line) = sequence.subtitles.get_mut(nth) else { return };
                    row(ui, "Text", "What the line says", &mut line.text, |ui, v| drop(ui.add(egui::TextEdit::multiline(v).desired_rows(2).desired_width(190.0))));
                    row(ui, "Seconds", "How long it's shown", &mut line.seconds, |ui, v| drop(ui.add(number(ui, v, 0.05, 0.0..=600.0, " s"))));
                }
                Key::Event(nth) => {
                    let Some(event) = sequence.events.get_mut(nth) else { return };
                    let events: Vec<(String, &'static str)> = scene.events.iter().map(|event| (event.clone(), icons::LIGHTNING)).collect();
                    row(ui, "Event", "The event sent to the object, as events.send sends one: one its class answers, or the engine's own (show, hide...)", &mut event.event, |ui, v| choice(ui, "timeline event", v, &events, "Event name"));
                }
                Key::Move(track, nth) => {
                    let Some(at) = sequence.tracks.get_mut(track).and_then(|track| track.keys.get_mut(nth)) else { return };
                    row(ui, "Location", "Where it is at this key, in metres", &mut at.translation, |ui, v| {
                        for axis in v.iter_mut() {
                            ui.add(number(ui, axis, 0.01, f32::MIN..=f32::MAX, " m"));
                        }
                    });
                    let (y, x, z) = at.rotation().to_euler(EulerRot::YXZ);
                    let mut turn = [x.to_degrees(), y.to_degrees(), z.to_degrees()];
                    let was = turn;
                    row(ui, "Rotation", "How it's turned at this key, in degrees (X, Y, Z)", &mut turn, |ui, v| {
                        for axis in v.iter_mut() {
                            ui.add(number(ui, axis, 0.5, -360.0..=360.0, "°"));
                        }
                    });
                    if turn != was {
                        at.rotation = Quat::from_euler(EulerRot::YXZ, turn[1].to_radians(), turn[0].to_radians(), turn[2].to_radians()).to_array();
                    }
                    row(ui, "Scale", "How big it is at this key", &mut at.scale, |ui, v| {
                        for axis in v.iter_mut() {
                            ui.add(number(ui, axis, 0.01, 0.0..=1000.0, ""));
                        }
                    });
                    details::field(ui, "Interpolation", "How it goes to the next key", &mut at.interp, &Interp::Linear, |ui, v| {
                        egui::ComboBox::from_id_salt("timeline interp").selected_text(if *v == Interp::Step { "Step" } else { "Linear" }).show_ui(ui, |ui| {
                            ui.radio_value(v, Interp::Linear, "Linear").on_hover_text("Moves evenly to the next key");
                            ui.radio_value(v, Interp::Step, "Step").on_hover_text("Stays until the next key");
                        });
                    });
                }
            }
        });
    });
}

/// The sequence's own settings.
fn sequence_section(panel: &mut Panel, sequence: &mut Sequence) {
    panel.section("Sequence", "sequence length frame rate fps blend out end", |ui, _| {
        details::grid(ui, "timeline sequence", |ui| {
            row(ui, "Length", "How long it plays, in seconds; it ends there", &mut sequence.length, |ui, v| drop(ui.add(number(ui, v, 0.05, 0.1..=3600.0, " s"))));
            row(ui, "Frame Rate", "Frames a second: keys go on frames as they're added and dragged", &mut sequence.fps, |ui, v| drop(ui.add(number(ui, v, 1.0, 1.0..=240.0, " fps"))));
            let hint = "Seconds the view takes to blend back to the player's own as it ends, if it cut to a camera (0: a cut)";
            details::field(ui, "Blend Out", hint, &mut sequence.blend_out, &0.0, |ui, v| drop(ui.add(number(ui, v, 0.01, 0.0..=60.0, " s"))));
        });
    });
}

#[cfg(test)]
#[path = "timeline_tests.rs"]
mod tests;
