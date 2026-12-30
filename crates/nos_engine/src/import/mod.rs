//! Import settings: how an asset's file is read, kept in a small file next to it
//! (`sofa.glb.import.ron`), with only what differs from the usual. No such file:
//! everything as usual. Unreal keeps these in the asset it makes of a file; here the
//! file itself is the asset, so they're beside it, to be seen and shared with it.
//!
//! Read wherever the file is read (the model loader, [`crate::render`]'s preparing of
//! textures, the sound loader), so everything that uses the file has them: objects of
//! a level, files game code and data files name, widgets, TVs, pictures of assets, the
//! bake, a game on its own.
//!
//! Not Bevy's own `.meta` files. Those hold a loader's whole settings, so a file for
//! one choice would fix all the others too; they know nothing of size, up axis or
//! collision; and the textures inside a model have none.
//!
//! What wins: the object's own setting, where there is the same one (an object with No
//! Collision isn't solid whatever its model's file says; its scale is times the
//! file's); then the file's; then the project's (Project Settings > Rendering: Sharp
//! Textures, Mipmaps).

pub mod reimport;
#[cfg(test)]
mod tests;

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU32, Ordering},
        Arc, RwLock,
    },
};

use bevy::{
    asset::{io::AssetSourceId, AssetPath, LoadContext},
    prelude::*,
    render::render_resource::TextureFormat,
};
use serde::{Deserialize, Serialize};

use crate::{anim::ClipFacts, sound::is_sound_file};

/// What a settings file's name ends with, after the asset's whole name.
pub const SETTINGS_ENDING: &str = ".import.ron";

/// Pictures that can be read.
pub const TEXTURE_EXTENSIONS: [&str; 6] = ["png", "jpg", "jpeg", "tga", "bmp", "ktx2"];

/// Models that can be read.
pub const MODEL_EXTENSIONS: [&str; 2] = ["glb", "gltf"];

/// The largest sides a texture can be limited to (0: not limited).
pub const LARGEST_CHOICES: [u32; 8] = [0, 2048, 1024, 512, 256, 128, 64, 32];

/// The least and most a model's file can be scaled by.
pub const SCALES: std::ops::RangeInclusive<f32> = 0.0001..=10_000.0;

/// What a model's file is read with.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ModelImport {
    /// Its size, times that of the file: 0.01 for one made in centimetres.
    #[serde(skip_serializing_if = "is_one")]
    pub scale: f32,
    /// Which way is up in the file.
    #[serde(skip_serializing_if = "is_usual")]
    pub up_axis: UpAxis,
    /// What its parts are solid as, while playing.
    #[serde(skip_serializing_if = "is_usual")]
    pub collision: ModelCollision,
    /// How the textures inside the file are shown. One beside it (a `.gltf`'s) has a
    /// settings file of its own.
    #[serde(skip_serializing_if = "is_usual")]
    pub textures: TextureQuality,
    /// Points to attach things to, besides those the file has.
    #[serde(skip_serializing_if = "is_usual")]
    pub points: Vec<ModelPoint>,
    /// What's told as its clips play ([`crate::anim::events`]).
    #[serde(skip_serializing_if = "is_usual")]
    pub events: Vec<ClipEvent>,
}

impl Default for ModelImport {
    fn default() -> Self {
        Self { scale: 1.0, up_axis: default(), collision: default(), textures: default(), points: default(), events: default() }
    }
}

impl ModelImport {
    /// The way its up axis turns what's in the file: a quarter turn back about X for Z.
    pub fn turn(&self) -> Quat {
        match self.up_axis {
            UpAxis::Y => Quat::IDENTITY,
            UpAxis::Z => Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2),
        }
    }

    /// Whether the file is read the same with `other`: they differ at most in what's
    /// added to it (its points and events), which nothing is read again for.
    pub fn reads_as(&self, other: &Self) -> bool {
        let read = |model: &Self| Self { points: default(), events: default(), ..model.clone() };
        read(self) == read(other)
    }
}

/// A point to attach things to that's kept with a model rather than in its file: used
/// as the file's own bones and empties are (`transform.attach_to`, `attach_points`,
/// `attach_point`). Where both have one of a name, this one is meant: it was put there
/// for it, and can be moved or renamed without opening the model in Blender. Unreal: a
/// socket of a mesh or skeleton.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ModelPoint {
    pub name: String,
    /// The bone, empty or object of the file it's on and moves with, by its name; "" for
    /// the model itself.
    #[serde(skip_serializing_if = "is_usual")]
    pub on: String,
    /// Where it is from there, in that part's own directions. In the file's metres, so
    /// before [`ModelImport::scale`]: it stays where it is on the model when that changes.
    #[serde(skip_serializing_if = "is_usual")]
    pub at: [f32; 3],
    /// The way it's turned there: degrees about X, Y and Z, as an object's Rotation.
    #[serde(skip_serializing_if = "is_usual")]
    pub turn: [f32; 3],
}

impl ModelPoint {
    /// Its place from the part it's on, in a model of this `scale`.
    pub fn place(&self, scale: f32) -> Transform {
        let [x, y, z] = self.turn.map(f32::to_radians);
        Transform::from_translation(Vec3::from(self.at) * scale).with_rotation(Quat::from_euler(EulerRot::YXZ, y, x, z))
    }

    /// Puts it at `place` from the part it's on, in a model of this `scale`.
    pub fn put(&mut self, place: Transform, scale: f32) {
        self.at = (place.translation / scale).to_array();
        let (y, x, z) = place.rotation.to_euler(EulerRot::YXZ);
        self.turn = [x, y, z].map(f32::to_degrees);
    }
}

/// What's the matter with one of a model's points.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PointTrouble {
    /// Another of them before it has its name: that one is meant.
    Twice,
    /// The file has no such part (any more): it's kept, but can't be used.
    PartGone,
    /// The file has a part of its name: this one is meant.
    OverFiles,
}

impl PointTrouble {
    /// For the `point` it's of, in words.
    pub fn said(&self, point: &ModelPoint) -> String {
        let ModelPoint { name, on, .. } = point;
        match self {
            Self::Twice => format!("there are two points named \"{name}\": the first one counts"),
            Self::PartGone => format!("the point \"{name}\" is on \"{on}\", which the file hasn't got (any more): it's kept, but nothing can be attached to it"),
            Self::OverFiles => format!("the point \"{name}\" has the name of a part of the file: things are attached to the point"),
        }
    }
}

/// What's the matter with each of `points` in a file whose named parts are `parts`.
pub fn trouble_with(points: &[ModelPoint], parts: &[String]) -> Vec<Option<PointTrouble>> {
    let has = |name: &str| parts.iter().any(|part| part == name);
    let trouble = |(nth, point): (usize, &ModelPoint)| {
        if points[..nth].iter().any(|before| before.name == point.name) {
            return Some(PointTrouble::Twice);
        }
        if !point.on.is_empty() && !has(&point.on) {
            return Some(PointTrouble::PartGone);
        }
        has(&point.name).then_some(PointTrouble::OverFiles)
    };
    points.iter().enumerate().map(trouble).collect()
}

/// Something told as a clip of a model plays past a moment of it ([`crate::anim::events`]):
/// a foot that's put down, a bell that's struck. Kept by the clip's name and by seconds,
/// so it stays when the file is exported again. Unreal: an Anim Notify.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ClipEvent {
    /// What the class of the object is told: `on_event(name, from)`.
    pub name: String,
    /// The clip it's in, as the file calls it.
    pub clip: String,
    /// Seconds from the clip's start, as it plays at its own speed.
    #[serde(skip_serializing_if = "is_usual")]
    pub at: f32,
}

/// How far past a clip's end, in seconds, an event still is at its very end: the same
/// length exported again is seldom the same number.
const AT_THE_END: f32 = 0.001;

impl ClipEvent {
    /// When it's told in its clip, as that's `length` seconds long now; never if it's
    /// past its end.
    pub fn moment(&self, length: f32) -> Option<f32> {
        (self.at <= length + AT_THE_END).then(|| self.at.min(length))
    }
}

/// What's the matter with one of a model's events.
#[derive(Clone, Debug, PartialEq)]
pub enum EventTrouble {
    /// The file has no such clip (any more): it's kept, but never told.
    ClipGone,
    /// The clip is only this many seconds long (now): it's kept, but never told.
    PastEnd(f32),
}

impl EventTrouble {
    /// For the `event` it's of, in words.
    pub fn said(&self, event: &ClipEvent) -> String {
        let ClipEvent { name, clip, at } = event;
        match self {
            Self::ClipGone => format!("the event \"{name}\" is in the clip \"{clip}\", which the file hasn't got (any more): it's kept, but never told"),
            Self::PastEnd(length) => format!("the event \"{name}\" is at {at:.2} s of the clip \"{clip}\", which is {length:.2} s long: it's kept, but never told"),
        }
    }
}

/// What's the matter with each of `events` in a file with these `clips`.
pub fn trouble_with_events(events: &[ClipEvent], clips: &[ClipFacts]) -> Vec<Option<EventTrouble>> {
    let trouble = |event: &ClipEvent| match clips.iter().find(|clip| clip.name == event.clip) {
        None => Some(EventTrouble::ClipGone),
        Some(clip) => event.moment(clip.seconds).is_none().then_some(EventTrouble::PastEnd(clip.seconds)),
    };
    events.iter().map(trouble).collect()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum UpAxis {
    /// As glTF has it, and Blender's exporter with +Y Up on (as it is unless changed).
    #[default]
    Y,
    /// Exported with +Y Up off: it's stood up again.
    Z,
}

/// What a model's parts (its meshes) are solid as (Unreal: a static mesh's simple
/// collision made on import, or its complex collision used as simple). An object with
/// physics is moved by shapes without dents: each part's [`Hull`](Self::Hull), or the
/// simple shape chosen. Parts of the file made to be its collision (named `UCX_`,
/// `UBX_`, `USP_` or `UCP_`, as for Unreal) are used instead of any of these but
/// [`None`](Self::None) ([`crate::physics::CollisionPart`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ModelCollision {
    /// Exactly what's drawn.
    #[default]
    Triangles,
    /// Each part as if wrapped tight: no dents or holes.
    Hull,
    /// Each part as the box around it.
    Box,
    /// Walked through. (An object with physics still has its hulls.)
    None,
    /// Each part as the ball round it: from the middle of its box to its furthest corner.
    Sphere,
    /// Each part as the capsule round it, along its box's longest side.
    Capsule,
}

impl ModelCollision {
    /// A simple shape instead of the triangles: a hull, box, sphere or capsule.
    pub fn is_simple(self) -> bool {
        matches!(self, Self::Hull | Self::Box | Self::Sphere | Self::Capsule)
    }
}

/// How a texture is shown.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TextureQuality {
    #[serde(skip_serializing_if = "is_usual")]
    pub filter: TextureFilter,
    #[serde(skip_serializing_if = "is_usual")]
    pub mipmaps: Mipmaps,
    /// Its longest side at most, in pixels: a bigger one is halved until it fits.
    /// 0: as big as it is.
    #[serde(skip_serializing_if = "is_usual")]
    pub largest: u32,
}

/// What a texture's file is read with.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TextureImport {
    /// [`TextureQuality::filter`].
    #[serde(skip_serializing_if = "is_usual")]
    pub filter: TextureFilter,
    /// [`TextureQuality::mipmaps`].
    #[serde(skip_serializing_if = "is_usual")]
    pub mipmaps: Mipmaps,
    /// [`TextureQuality::largest`].
    #[serde(skip_serializing_if = "is_usual")]
    pub largest: u32,
    #[serde(skip_serializing_if = "is_usual")]
    pub holds: TextureHolds,
}

impl TextureImport {
    pub fn quality(&self) -> TextureQuality {
        TextureQuality { filter: self.filter, mipmaps: self.mipmaps, largest: self.largest }
    }
}

/// How a texture looks up close.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum TextureFilter {
    /// Project Settings > Rendering > Sharp Textures.
    #[default]
    Project,
    /// Its pixels are seen.
    Blocky,
    /// Blurred between its pixels.
    Smooth,
}

/// Whether a texture has smaller copies of itself for far away.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Mipmaps {
    /// Project Settings > Rendering > Mipmaps.
    #[default]
    Project,
    On,
    Off,
}

/// What a texture's numbers are.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum TextureHolds {
    /// As what uses it says: a model's normal and roughness maps are data, others
    /// colours.
    #[default]
    Automatic,
    /// Colours, as a person picked them (Blender: sRGB).
    Colour,
    /// Numbers to be read as they are: a normal map, heights, noise for a screen
    /// effect (Blender: Non-Color).
    Data,
}

/// What a sound's file is read with.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SoundImport {
    #[serde(skip_serializing_if = "is_usual")]
    pub decoding: SoundDecoding,
    /// The part a loop plays over and over: the sound is played once from its start to
    /// the region's end, then the region again and again without a gap. None: all of it
    /// loops. Only where it loops (an object's or game code's sound that loops, without
    /// a pause between repeats); played once, it's heard whole. Unreal: a Sound Wave's
    /// loop region (`FSoundWaveCuePoint` with `bIsLoopRegion`); Godot: an
    /// AudioStreamWAV's Loop Begin and Loop End.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub loop_region: Option<LoopRegion>,
    /// What it says, as lines of text each from a time into it: a voice line. As it
    /// plays (from anywhere: a placed sound, game code, a sequence) each line is told
    /// to every class (`on_subtitle`), shown until the next or the sound's end; a
    /// game's own widget shows them. Unreal: a Sound Wave's `Subtitles`
    /// (`FSubtitleCue`), told through `UAudioComponent::OnQueueSubtitles`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub subtitles: Vec<SubtitleLine>,
}

/// A line of a sound's subtitles: its text, from `time` seconds into the sound, shown
/// for `seconds`, or with 0 until the next line or the sound's end (a file written
/// before it had seconds reads as 0). Unreal: `FSubtitleCue` (its `Time`), with the
/// duration of a Subtitle asset's cue.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SubtitleLine {
    pub time: f32,
    pub text: String,
    /// How long it's shown; 0: until the next line or the sound's end. Never past
    /// the next line, which takes its place.
    #[serde(skip_serializing_if = "is_zero")]
    pub seconds: f32,
}

fn is_zero(seconds: &f32) -> bool {
    *seconds == 0.0
}

impl SubtitleLine {
    /// Seconds into its sound where it's taken off: after its own seconds, or at
    /// `next` (the next line's time, or the sound's end), whichever comes first.
    pub fn ends(&self, next: f32) -> f32 {
        match self.seconds {
            seconds if seconds > 0.0 => (self.time + seconds).min(next),
            _ => next,
        }
    }
}

/// From where to where in a sound a loop goes round, in seconds from its start.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LoopRegion {
    pub start: f64,
    /// Not heard itself: the sound goes on at `start` here. Past the sound's end, the end.
    pub end: f64,
}

impl LoopRegion {
    /// As it's used in a sound `seconds` long of `rate` samples a second: cut at its end;
    /// none if what's left isn't a sample long at that rate, each end rounded to a sample
    /// as it's played (it starts at or after the sound's end, or both ends are on one
    /// sample, a loop that would never end), so all of it loops then.
    pub fn within(self, seconds: f64, rate: u32) -> Option<Self> {
        let end = self.end.min(seconds);
        let sample = |at: f64| (at * f64::from(rate)).round();
        (self.start >= 0.0 && sample(end) > sample(self.start)).then_some(Self { start: self.start, end })
    }

    /// Where a sound `at` seconds into its file is once it went round the region as often
    /// as it had to: the same within it as past its end. Before the region's end, `at`.
    pub fn wrap(self, at: f64) -> f64 {
        let length = self.end - self.start;
        if at < self.end || length <= 0.0 {
            return at;
        }
        self.start + (at - self.start) % length
    }
}

/// When a sound's file is unpacked.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SoundDecoding {
    /// As it's loaded: starts at once, and takes about 20 MB a minute.
    #[default]
    WhenLoaded,
    /// A little at a time as it plays: for music and long ambience, which then take
    /// only as much memory as their file is big.
    WhilePlaying,
}

fn is_usual<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

fn is_one(value: &f32) -> bool {
    *value == 1.0
}

/// The settings of one asset's file, of its kind.
#[derive(Clone, Debug, PartialEq)]
pub enum ImportSettings {
    Model(ModelImport),
    Texture(TextureImport),
    Sound(SoundImport),
}

impl ImportSettings {
    /// The usual ones for a file, by its ending; `None` for a kind that has none
    /// (levels, prefabs, shaders...).
    pub fn usual(asset: &str) -> Option<Self> {
        let ending = asset.rsplit_once('.')?.1.to_ascii_lowercase();
        if MODEL_EXTENSIONS.contains(&ending.as_str()) {
            Some(Self::Model(default()))
        } else if TEXTURE_EXTENSIONS.contains(&ending.as_str()) {
            Some(Self::Texture(default()))
        } else {
            is_sound_file(asset).then(|| Self::Sound(default()))
        }
    }

    /// What a settings file's text says for `asset`, or why it can't be read.
    pub fn from_text(asset: &str, text: &str) -> Result<Self, String> {
        let said = |error: ron::error::SpannedError| format!("{} (line {})", error.code, error.position.line);
        Ok(match Self::usual(asset).ok_or("this kind of file has no import settings")? {
            Self::Model(_) => {
                let model: ModelImport = ron::from_str(text).map_err(said)?;
                if !SCALES.contains(&model.scale) {
                    return Err(format!("scale: {} isn't between {} and {}", model.scale, SCALES.start(), SCALES.end()));
                }
                if model.points.iter().any(|point| point.name.trim().is_empty()) {
                    return Err("points: one has no name".into());
                }
                if let Some(point) = model.points.iter().find(|point| !point.at.iter().chain(&point.turn).all(|number| number.is_finite())) {
                    return Err(format!("points: \"{}\" is nowhere", point.name));
                }
                if model.events.iter().any(|event| event.name.trim().is_empty()) {
                    return Err("events: one has no name".into());
                }
                if let Some(event) = model.events.iter().find(|event| !(event.at.is_finite() && event.at >= 0.0)) {
                    return Err(format!("events: \"{}\" is never", event.name));
                }
                Self::Model(model)
            }
            Self::Texture(_) => Self::Texture(ron::from_str(text).map_err(said)?),
            Self::Sound(_) => {
                let sound: SoundImport = ron::from_str(text).map_err(said)?;
                if let Some(LoopRegion { start, end }) = sound.loop_region {
                    if !(start.is_finite() && end.is_finite() && start >= 0.0 && end > start) {
                        return Err(format!("loop_region: from {start} to {end} s isn't a part of a sound"));
                    }
                }
                Self::Sound(sound)
            }
        })
    }

    /// What's written in the settings file: only what differs from the usual.
    pub fn text(&self) -> String {
        let pretty = ron::ser::PrettyConfig::new().struct_names(false);
        let text = match self {
            Self::Model(model) => ron::ser::to_string_pretty(model, pretty),
            Self::Texture(texture) => ron::ser::to_string_pretty(texture, pretty),
            Self::Sound(sound) => ron::ser::to_string_pretty(sound, pretty),
        };
        text.unwrap_or_default() + "\n"
    }

    pub fn is_usual(&self) -> bool {
        match self {
            Self::Model(model) => is_usual(model),
            Self::Texture(texture) => is_usual(texture),
            Self::Sound(sound) => is_usual(sound),
        }
    }

    /// Those of the asset file `asset` (on disk); the usual ones if it has no settings
    /// file. `Err` in words if that can't be read.
    pub fn load(asset: &Path) -> Result<Self, String> {
        let name = asset.to_string_lossy();
        let usual = Self::usual(&name).ok_or("this kind of file has no import settings")?;
        match std::fs::read_to_string(settings_file(asset)) {
            Ok(text) => Self::from_text(&name, &text),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(usual),
            Err(error) => Err(error.to_string()),
        }
    }

    /// Writes them beside the asset file `asset` (on disk). With nothing but the usual,
    /// there's no file: one that was there is deleted.
    pub fn save(&self, asset: &Path) -> Result<(), String> {
        let file = settings_file(asset);
        if !self.is_usual() {
            return crate::level::write_safely(&file, &self.text());
        }
        match std::fs::remove_file(&file) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(format!("{}: {error}", file.display())),
            _ => Ok(()),
        }
    }
}

/// The settings file of the asset file `asset`: there only if something in it differs
/// from the usual.
pub fn settings_file(asset: &Path) -> PathBuf {
    let mut name = asset.as_os_str().to_owned();
    name.push(SETTINGS_ENDING);
    name.into()
}

/// The asset whose settings file `path` is, by its name; `None` if it isn't one.
pub fn asset_of_settings(path: &str) -> Option<&str> {
    let at = path.len().checked_sub(SETTINGS_ENDING.len())?;
    let ending = path.get(at..)?;
    ending.eq_ignore_ascii_case(SETTINGS_ENDING).then(|| &path[..at]).filter(|asset| !asset.is_empty())
}

/// The files the `.gltf` file `gltf` (on disk) is made of besides itself, as paths from
/// its folder: its data and its textures. (A `.glb` has them inside.) `Err` in words
/// where one isn't in its folder or a folder in that, so it can't be kept together.
pub fn files_of_gltf(gltf: &Path) -> Result<Vec<String>, String> {
    let bytes = std::fs::read(gltf).map_err(|e| e.to_string())?;
    let files = files_a_model_names(&gltf.to_string_lossy(), &bytes)?;
    // Only plain names down from its folder: no "..", no drive, no "C:" or "#".
    let plain = |part: &str| !part.is_empty() && !part.starts_with('.') && !part.contains(['\\', ':', '#', '*', '?']);
    if let Some(file) = files.iter().find(|file| !file.split('/').all(plain)) {
        return Err(format!("it uses {file}, which isn't in its folder"));
    }
    Ok(files)
}

/// The files a model's file names besides itself, as its JSON writes them (from its
/// folder, `%20` and the like read as letters): its buffers' and pictures' `uri`s, each
/// once, but those written inside it (`data:`). `file` is its name, `.gltf` or `.glb`
/// (a `.glb`'s JSON is its first chunk); `bytes` what's in it. `Err` in words where it
/// can't be read as one.
pub fn files_a_model_names(file: &str, bytes: &[u8]) -> Result<Vec<String>, String> {
    let json = if file.to_ascii_lowercase().ends_with(".glb") {
        glb_json(bytes).ok_or("it isn't a .glb")?
    } else {
        bytes
    };
    let json: serde_json::Value = serde_json::from_slice(json).map_err(|e| e.to_string())?;
    let mut files = Vec::new();
    for list in ["buffers", "images"] {
        for uri in json[list].as_array().into_iter().flatten().filter_map(|one| one["uri"].as_str()) {
            if uri.starts_with("data:") {
                continue; // written in the file itself
            }
            let file = without_percents(uri);
            if !files.contains(&file) {
                files.push(file);
            }
        }
    }
    Ok(files)
}

/// The JSON of a `.glb`: its first chunk, after the 12 bytes saying it's one (`glTF`,
/// its version and length) and the chunk's length and kind (`JSON`).
fn glb_json(bytes: &[u8]) -> Option<&[u8]> {
    let word = |at: usize| bytes.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    if bytes.get(..4) != Some(b"glTF") || word(16)? != 0x4E4F_534A {
        return None;
    }
    bytes.get(20..20usize.checked_add(word(12)? as usize)?)
}

/// `%20` and the like as the letters they stand for.
fn without_percents(uri: &str) -> String {
    let (bytes, mut text, mut at) = (uri.as_bytes(), Vec::new(), 0);
    while at < bytes.len() {
        let letter = bytes.get(at + 1..at + 3).and_then(|two| u8::from_str_radix(std::str::from_utf8(two).ok()?, 16).ok());
        match letter.filter(|_| bytes[at] == b'%') {
            Some(letter) => (text.push(letter), at += 3).1,
            None => (text.push(bytes[at]), at += 1).1,
        }
    }
    String::from_utf8_lossy(&text).into_owned()
}

// ---------------------------------------------------------------------------
// Reading them where files are read
// ---------------------------------------------------------------------------

/// A settings file's path as an asset, in the same place as `asset`'s.
fn settings_path(asset: &AssetPath<'static>) -> AssetPath<'static> {
    AssetPath::from_path(&settings_file(asset.path())).with_source(asset.source().clone_owned()).into_owned()
}

/// What's read, or the usual ones; said in the log if the file can't be read.
fn or_usual(asset: &AssetPath<'static>, bytes: Option<Vec<u8>>) -> Option<ImportSettings> {
    let name = asset.path().to_string_lossy();
    let usual = ImportSettings::usual(&name)?;
    let Some(bytes) = bytes else { return Some(usual) };
    let read = String::from_utf8(bytes).map_err(|_| "it isn't text".to_owned()).and_then(|text| ImportSettings::from_text(&name, &text));
    Some(read.unwrap_or_else(|why| {
        warn!("{name}{SETTINGS_ENDING} can't be read, so {name} is read as usual: {why}");
        usual
    }))
}

/// For a loader: the settings of the file it's reading.
pub(crate) async fn while_loading(context: &mut LoadContext<'_>) -> Option<ImportSettings> {
    let asset = context.asset_path().clone().without_label().into_owned();
    let bytes = context.read_asset_bytes(settings_path(&asset)).await.ok();
    or_usual(&asset, bytes)
}

/// For a file Bevy's own loader read: its settings, read now.
pub(crate) fn of_file(server: &AssetServer, asset: &AssetPath<'static>) -> Option<ImportSettings> {
    let source = server.get_source(asset.source()).ok()?;
    let path = settings_file(asset.path());
    let bytes = bevy::tasks::block_on(async {
        let mut bytes = Vec::new();
        let mut reader = source.reader().read(&path).await.ok()?;
        reader.read_to_end(&mut bytes).await.ok()?;
        Some(bytes)
    });
    or_usual(asset, bytes)
}

/// The settings of the model files read so far, by their path: what's needed of them
/// after the file is read (its collision, how its textures are shown, its points and
/// events).
#[derive(Resource, Clone, Default)]
pub struct ModelImports(Arc<RwLock<HashMap<String, ModelImport>>>, Arc<AtomicU32>);

impl ModelImports {
    /// Those `path` (in `assets/`) was read with; the usual ones if it has none.
    pub fn of(&self, path: &str) -> ModelImport {
        let path = path.split('#').next().unwrap_or(path);
        self.0.read().ok().and_then(|all| all.get(&path.replace('\\', "/")).cloned()).unwrap_or_default()
    }

    /// [`ModelImports::of`] for the file an asset is from or in.
    pub(crate) fn at(&self, path: &AssetPath) -> ModelImport {
        self.0.read().ok().and_then(|all| all.get(&key(path)).cloned()).unwrap_or_default()
    }

    /// `path` was read with these.
    pub(crate) fn remember(&self, path: &AssetPath, model: &ModelImport) {
        let Ok(mut all) = self.0.write() else { return };
        // Only what differs: most files have none.
        match is_usual(model) {
            true => all.remove(&key(path)),
            false => all.insert(key(path), model.clone()),
        };
        self.1.fetch_add(1, Ordering::Relaxed);
    }

    /// The events in the clips of the file an asset is from or in.
    pub(crate) fn events_at(&self, path: &AssetPath) -> Vec<ClipEvent> {
        self.0.read().ok().and_then(|all| all.get(&key(path)).map(|model| model.events.clone())).unwrap_or_default()
    }

    /// `path` (in `assets/`) has other points or events now, read again or not.
    fn change_added(&self, path: &str, change: impl FnOnce(&mut ModelImport)) {
        let mut model = self.of(path);
        change(&mut model);
        self.remember(&AssetPath::from(path.to_owned()), &model);
    }

    /// Another number once anything in them changed.
    pub(crate) fn version(&self) -> u32 {
        self.1.load(Ordering::Relaxed)
    }
}

/// A path as objects name it: `Models/sofa.glb`, `embedded://...` for other places.
fn key(path: &AssetPath) -> String {
    let file = path.path().to_string_lossy().replace('\\', "/");
    match path.source() {
        AssetSourceId::Default => file,
        AssetSourceId::Name(source) => format!("{source}://{file}"),
    }
}

impl TextureHolds {
    /// The kind of pixels `format` is when read this way.
    pub(crate) fn format(self, format: TextureFormat) -> TextureFormat {
        match self {
            Self::Automatic => format,
            Self::Colour => format.add_srgb_suffix(),
            Self::Data => format.remove_srgb_suffix(),
        }
    }
}

/// The settings files' side of the engine: [`ModelImports`], and seeing changed files
/// ([`reimport`]).
pub struct ImportPlugin;

impl Plugin for ImportPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ModelImports>().add_plugins(reimport::ReimportPlugin);
    }
}
