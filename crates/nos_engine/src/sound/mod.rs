//! Sound: ambience, effects and footsteps, with distance, direction and walls.
//! Plan and status: `docs/roadmap/SOUND.md`.
//!
//! * [`SoundSource`]: a sound and how it plays. Placed in a level it's what
//!   Unreal calls an Ambient Sound; code plays one with `sound.play`.
//! * [`Attenuation`]: how far it carries.
//! * [`Footsteps`]: what walking on an object sounds like.
//! * [`Voice`]: a sound that is playing. Works without a sound card too, so
//!   game code can be tested.
//! * [`SoundGroupLevels`]: the groups' volumes as game code and ducking set them while playing.
//! * [`mixer`]: makes the loudest voices audible.
//! * [`wave`]: what tools show of a sound file: its header, its wave.

pub mod mixer;
pub mod wave;
pub mod zone;
#[cfg(test)]
mod tests;

use std::{collections::HashMap, io::Cursor, sync::Arc};

use avian3d::prelude::{CollisionLayers, LayerMask, SpatialQuery, SpatialQueryFilter};
use bevy::{
    asset::{io::Reader, AssetLoader, LoadContext},
    ecs::system::SystemParam,
    prelude::*,
    transform::TransformSystem,
};
use kira::sound::{static_sound::StaticSoundData, streaming::StreamingSoundData, FromFileError};
use serde::{Deserialize, Serialize};

use self::zone::{update_acoustics, Acoustics};
use crate::{
    actor::{due_events, engine_answers, PlaySet, StopSet},
    asset_root,
    character::{Character, CharacterMotion},
    detached_view::DetachedView,
    import::{self, ImportSettings, LoopRegion, SoundDecoding, SoundImport, SubtitleLine},
    pause::{not_paused, FrameClock},
    physics::ColliderOwner,
    player::PlayerCamera,
    project::ProjectSettings,
    EngineMode,
};

/// Files that can be played.
pub const SOUND_EXTENSIONS: [&str; 4] = ["wav", "ogg", "mp3", "flac"];

#[derive(Default)]
pub struct SoundPlugin {
    /// Don't open a sound device (tests). An unattended run doesn't either.
    pub silent: bool,
}

impl Plugin for SoundPlugin {
    fn build(&self, app: &mut App) {
        app.init_asset::<SoundFile>()
            .register_asset_loader(SoundLoader)
            .init_resource::<SoundVolumes>()
            .init_resource::<SoundGroupLevels>()
            .init_resource::<SoundPicker>()
            .init_resource::<Acoustics>()
            .add_systems(
                Update,
                (
                    (start_sources, play_on_events).chain().in_set(PlaySet::Actors),
                    footsteps.after(PlaySet::Movement).run_if(in_state(EngineMode::Playing)).run_if(not_paused),
                ),
            )
            .add_systems(
                PostUpdate,
                (update_acoustics, hear_changed_files, update_voices, mix_groups).chain().after(TransformSystem::TransformPropagate),
            )
            .add_systems(crate::level::opening::LevelClosedInPlay, stop_closed_levels_voices)
            .add_systems(OnEnter(EngineMode::Playing), (stop_everything, forget_folders, forget_mix))
            .add_systems(
                OnExit(EngineMode::Playing),
                (stop_everything, forget_started, forget_mix).in_set(StopSet::Cleanup),
            );
        if !self.silent && !crate::settings::is_unattended() {
            app.add_plugins(mixer::MixerPlugin);
        }
    }
}

// ---------------------------------------------------------------------------
// Files
// ---------------------------------------------------------------------------

/// A loaded sound file, unpacked as its import settings say ([`crate::import::SoundImport`]),
/// with the part of it a loop goes round.
#[derive(Asset, TypePath, Clone)]
pub struct SoundFile {
    pub data: SoundData,
    /// Its import settings' loop region as it's used ([`LoopRegion::within`] its length).
    loop_region: Option<LoopRegion>,
    /// Its import settings' subtitle lines, by time.
    subtitles: Arc<[SubtitleLine]>,
}

/// A sound file's sound.
#[derive(Clone)]
pub enum SoundData {
    /// All of it, ready to be heard.
    Decoded(StaticSoundData),
    /// As it is in its file, unpacked a little at a time as it plays. (Kept in memory
    /// and not read from the disk meanwhile, so its file can be replaced; packed it's
    /// small.)
    Packed { bytes: Arc<[u8]>, seconds: f64, rate: u32 },
}

/// A sound unpacked as it plays.
pub(crate) type Streamed = StreamingSoundData<FromFileError>;

impl From<SoundData> for SoundFile {
    /// One that loops whole.
    fn from(data: SoundData) -> Self {
        Self { data, loop_region: None, subtitles: Arc::new([]) }
    }
}

impl SoundFile {
    /// The memory its sound takes: unpacked, or as it is in its file (`stats memory`).
    pub fn bytes(&self) -> usize {
        match &self.data {
            SoundData::Decoded(sound) => std::mem::size_of_val(&*sound.frames),
            SoundData::Packed { bytes, .. } => bytes.len(),
        }
    }

    pub fn seconds(&self) -> f32 {
        self.length() as f32
    }

    /// How long it is, in seconds, to the sample.
    pub fn length(&self) -> f64 {
        match &self.data {
            SoundData::Decoded(sound) => sound.duration().as_secs_f64(),
            SoundData::Packed { seconds, .. } => *seconds,
        }
    }

    /// Its samples a second.
    pub fn rate(&self) -> u32 {
        match &self.data {
            SoundData::Decoded(sound) => sound.sample_rate,
            SoundData::Packed { rate, .. } => *rate,
        }
    }

    /// The part of it a loop goes round, as its import settings have it (cut at its end),
    /// once it was played to its end; none if all of it loops.
    pub fn loop_region(&self) -> Option<LoopRegion> {
        self.loop_region
    }

    /// What it says, as its import settings have it: lines by time, the first first.
    pub fn subtitles(&self) -> &[SubtitleLine] {
        &self.subtitles
    }

    /// Its subtitle lines, shared.
    pub(crate) fn subtitle_lines(&self) -> Arc<[SubtitleLine]> {
        self.subtitles.clone()
    }

    /// The same with these subtitle lines (sorted by time), for tools and tests.
    pub fn with_subtitles(mut self, mut lines: Vec<SubtitleLine>) -> Self {
        lines.retain(|line| line.time.is_finite());
        lines.sort_by(|a, b| a.time.total_cmp(&b.time));
        self.subtitles = lines.into();
        self
    }

    /// A file's bytes as its import `settings` say, as the engine loads it (for tools and
    /// tests). What can't be streamed (its length isn't known from its start,
    /// [`says_how_long`]) is unpacked whole.
    pub fn read(bytes: Vec<u8>, settings: &SoundImport) -> Result<Self, FromFileError> {
        let data = SoundData::read(bytes, settings.decoding)?;
        let mut file = Self::from(data);
        file.loop_region = settings.loop_region.and_then(|region| region.within(file.length(), file.rate()));
        Ok(file.with_subtitles(settings.subtitles.clone()))
    }

    /// The loudest sample in each of `count` equal parts, 0 to 1, for a picture. It
    /// unpacks all of a packed one: not for every frame.
    pub fn peaks(&self, count: usize) -> Vec<f32> {
        let unpacked;
        let frames = match &self.data {
            SoundData::Decoded(sound) => &sound.frames,
            SoundData::Packed { bytes, .. } => match StaticSoundData::from_cursor(Cursor::new(bytes.clone())) {
                Ok(sound) => {
                    unpacked = sound.frames;
                    &unpacked
                }
                Err(_) => return vec![0.0; count],
            },
        };
        (0..count)
            .map(|i| {
                let part = i * frames.len() / count..(i + 1) * frames.len() / count;
                frames[part].iter().fold(0.0f32, |p, f| p.max(f.left.abs()).max(f.right.abs()))
            })
            .collect()
    }
}

impl SoundData {
    fn read(bytes: Vec<u8>, decoding: SoundDecoding) -> Result<Self, FromFileError> {
        if decoding == SoundDecoding::WhilePlaying && says_how_long(&bytes) {
            let bytes: Arc<[u8]> = bytes.into();
            return match streamed(&bytes) {
                Ok(sound) => {
                    let seconds = sound.duration().as_secs_f64();
                    // (Its rate, as its length is worked out from it.)
                    let rate = (sound.num_frames() as f64 / seconds.max(1e-9)).round() as u32;
                    Ok(Self::Packed { seconds, rate, bytes })
                }
                Err(_) => StaticSoundData::from_cursor(Cursor::new(bytes)).map(Self::Decoded),
            };
        }
        StaticSoundData::from_cursor(Cursor::new(bytes)).map(Self::Decoded)
    }
}

/// Whether a sound's file says how long it is. An .mp3 only does in a first frame some
/// programs write (its Xing, Info or VBRI tag); else its length is a guess, from which
/// one with quiet parts is far off, and a loop would wait for an end that never comes.
fn says_how_long(bytes: &[u8]) -> bool {
    // After its title and such, if it has any: ten bytes, four of them its length in
    // sevens of bits.
    let title = match bytes {
        [b'I', b'D', b'3', _, _, _, a, b, c, d, ..] => [a, b, c, d].iter().fold(0, |size, part| size << 7 | (**part & 0x7f) as usize) + 10,
        _ => 0,
    };
    let sound = bytes.get(title..).unwrap_or_default();
    if [b"RIFF", b"OggS", b"fLaC"].iter().any(|kind| sound.starts_with(*kind)) {
        return true;
    }
    let start = &sound[..sound.len().min(4096)];
    let at = |tag: &[u8]| start.windows(tag.len()).position(|part| part == tag);
    // (Its first flag: the number of frames is there.)
    let counted = |tag: &[u8]| at(tag).and_then(|at| start.get(at + 7)).is_some_and(|flags| flags & 1 == 1);
    counted(b"Xing") || counted(b"Info") || at(b"VBRI").is_some()
}

fn streamed(bytes: &Arc<[u8]>) -> Result<Streamed, FromFileError> {
    StreamingSoundData::from_cursor(Cursor::new(bytes.clone()))
}

pub(crate) struct SoundLoader;

impl AssetLoader for SoundLoader {
    type Asset = SoundFile;
    type Settings = ();
    type Error = std::io::Error;

    async fn load(
        &self,
        reader: &mut dyn Reader,
        _: &(),
        context: &mut LoadContext<'_>,
    ) -> Result<SoundFile, Self::Error> {
        let mut bytes = Vec::new();
        reader.read_to_end(&mut bytes).await?;
        let settings = match import::while_loading(context).await {
            Some(ImportSettings::Sound(sound)) => sound,
            _ => default(),
        };
        let started = std::time::Instant::now();
        let sound = SoundFile::read(bytes, &settings).map_err(std::io::Error::other)?;
        let file = context.asset_path();
        crate::frame_timing::add_part(crate::frame_timing::PartKind::Job, &format!("Sound read: {file}"), started.elapsed());
        if settings.decoding == SoundDecoding::WhilePlaying && matches!(sound.data, SoundData::Decoded(_)) {
            warn!("{file} can't be unpacked while it plays, as it doesn't say how long it is: it's unpacked as it's loaded");
        }
        if let (Some(region), None) = (settings.loop_region, sound.loop_region) {
            let seconds = sound.length();
            warn!("{file}'s loop region, from {} s, isn't in it ({seconds:.3} s long): all of it loops", region.start);
        }
        Ok(sound)
    }

    fn extensions(&self) -> &[&str] {
        &SOUND_EXTENSIONS
    }
}

pub fn is_sound_file(path: &str) -> bool {
    path.rsplit_once('.')
        .is_some_and(|(_, ending)| SOUND_EXTENSIONS.iter().any(|e| ending.eq_ignore_ascii_case(e)))
}

/// Chooses files from folders, and other things that should vary.
#[derive(Resource)]
pub struct SoundPicker {
    /// What's in each folder used, and the last one played.
    folders: HashMap<String, (Vec<String>, usize)>,
    random: u32,
}

impl Default for SoundPicker {
    fn default() -> Self {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
        Self { folders: default(), random: now.map_or(1, |n| n.subsec_nanos()) | 1 }
    }
}

impl SoundPicker {
    /// 0 to 1.
    fn random(&mut self) -> f32 {
        self.random ^= self.random << 13;
        self.random ^= self.random >> 17;
        self.random ^= self.random << 5;
        (self.random >> 8) as f32 / (1 << 24) as f32
    }

    /// Around 1, at most `amount` away.
    fn vary(&mut self, amount: f32) -> f32 {
        (1.0 + (self.random() * 2.0 - 1.0) * amount).max(0.05)
    }

    /// `path` itself, or a file in that folder: a different one than last time.
    fn file(&mut self, path: &str) -> Option<String> {
        if path.is_empty() || is_sound_file(path) {
            return (!path.is_empty()).then(|| path.to_owned());
        }
        if !self.folders.contains_key(path) {
            let mut files: Vec<String> = std::fs::read_dir(asset_root().join(path))
                .into_iter()
                .flatten()
                .flatten()
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .filter(|name| is_sound_file(name))
                .map(|name| format!("{path}/{name}"))
                .collect();
            files.sort();
            if files.is_empty() {
                warn!("No sounds in assets/{path}");
            }
            self.folders.insert(path.to_owned(), (files, usize::MAX));
        }
        let random = self.random();
        let (files, last) = self.folders.get_mut(path)?;
        let others = if *last < files.len() && files.len() > 1 { files.len() - 1 } else { files.len() };
        let mut choice = ((random * others as f32) as usize).min(others.checked_sub(1)?);
        if others < files.len() && choice >= *last {
            choice += 1;
        }
        *last = choice;
        files.get(choice).cloned()
    }
}

/// Files may have been added since.
fn forget_folders(mut picker: ResMut<SoundPicker>) {
    picker.folders.clear();
}

// ---------------------------------------------------------------------------
// What a sound is
// ---------------------------------------------------------------------------

/// The groups sounds named before a game listed its own (Project Settings >
/// Sound), read from older levels' `bus` and kept as the group's name.
#[derive(Clone, Copy, Debug, Deserialize)]
enum OldGroup {
    Effects,
    Ambience,
    Music,
    Voice,
    Interface,
}

/// The volumes set while the game runs, 0 to 1, on top of each group's own in
/// Project Settings > Sound: everything, and each group by its name (the
/// editor's Tools > Sound Volumes; a player's own are their settings',
/// [`PlayerVolumes`](crate::settings::PlayerVolumes)). A group not listed is at 1.
/// Unreal: a Sound Mix's class adjusters.
#[derive(Resource, Clone, Debug, PartialEq)]
pub struct SoundVolumes {
    pub master: f32,
    pub groups: HashMap<String, f32>,
}

impl Default for SoundVolumes {
    fn default() -> Self {
        Self { master: 1.0, groups: HashMap::new() }
    }
}

impl SoundVolumes {
    /// The volume set for the group called `name`, 1 if none was.
    pub fn group(&self, name: &str) -> f32 {
        self.groups.get(name.trim()).copied().unwrap_or(1.0)
    }

    /// Sets the group `name`'s volume, kept between 0 and 1.
    pub fn set_group(&mut self, name: &str, volume: f32) {
        self.groups.insert(name.trim().to_owned(), crate::project::clamp_group_volume(volume));
    }
}

/// A volume on its way to another, at its own pace.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Fade {
    now: f32,
    target: f32,
    /// How fast it goes down, and up, a second.
    down: f32,
    up: f32,
}

impl Fade {
    const FULL: Self = Self { now: 1.0, target: 1.0, down: 0.0, up: 0.0 };

    /// To `target` over `seconds` from where it is now; at once for 0 or less.
    fn to(&mut self, target: f32, seconds: f32) {
        if !(seconds > 0.0) {
            self.now = target;
        }
        let rate = if seconds > 0.0 { (target - self.now).abs() / seconds } else { 0.0 };
        (self.target, self.down, self.up) = (target, rate, rate);
    }

    fn step(&mut self, seconds: f32) {
        self.now = if self.target < self.now {
            (self.now - self.down * seconds).max(self.target)
        } else {
            (self.now + self.up * seconds).min(self.target)
        };
    }

    fn is_full(&self) -> bool {
        self.now == 1.0 && self.target == 1.0
    }
}

/// The groups' volumes as game code and ducking have them while playing, on
/// top of each group's own and [`SoundVolumes`] (Tools > Sound Volumes, which
/// they leave alone): what `sound.set_group_volume` set, going there over the
/// time it was given, and how far down the groups that duck it have it
/// ([`ProjectSoundGroup::ducking`](crate::project::ProjectSoundGroup::ducking))
/// while their sounds are heard. Forgotten as play starts and stops. Unreal: what
/// a Sound Mix's class adjusters do, pushed from code
/// (`UGameplayStatics::SetSoundMixClassOverride`) or by a Sound Class's passive
/// modifiers.
#[derive(Resource, Clone, Debug, Default, PartialEq)]
pub struct SoundGroupLevels {
    /// By group name.
    set: HashMap<String, Fade>,
    ducked: HashMap<String, Fade>,
}

impl SoundGroupLevels {
    /// The group `name`'s volume from both now, 0 to 1: what game code set times its ducking.
    pub fn of(&self, name: &str) -> f32 {
        self.from_code(name) * self.ducked(name)
    }

    /// Where game code's volume for the group `name` has got to, 1 if it set none.
    pub fn from_code(&self, name: &str) -> f32 {
        self.set.get(name.trim()).map_or(1.0, |fade| fade.now)
    }

    /// How far down the groups that duck the group `name` have it now, 1 if none do.
    pub fn ducked(&self, name: &str) -> f32 {
        self.ducked.get(name.trim()).map_or(1.0, |fade| fade.now)
    }

    /// Brings game code's volume for the group `name` to `volume` (kept between 0
    /// and 1) over `seconds`, from where it is now.
    pub fn set_from_code(&mut self, name: &str, volume: f32, seconds: f32) {
        let fade = self.set.entry(name.trim().to_owned()).or_insert(Fade::FULL);
        fade.to(crate::project::clamp_group_volume(volume), seconds);
    }
}

/// Where a sound is at full volume.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum SoundShape {
    /// Within this many metres.
    Sphere { radius: f32 },
    /// In a box of this size, for example a whole room. Turns with the object.
    Box { size: [f32; 3] },
}

/// How the volume drops from the shape's edge to the end of the falloff.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum FalloffCurve {
    /// Evenly.
    Linear,
    /// Fast at first, then slowly. Right for most things.
    #[default]
    Natural,
    /// Very fast at first: small sounds that are only clear up close.
    Steep,
}

/// How far a sound carries (Unreal: Sound Attenuation).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Attenuation {
    pub shape: SoundShape,
    /// Metres from the shape's edge to silence.
    pub falloff: f32,
    pub curve: FalloffCurve,
    /// How much gets through walls and closed doors: 0 nothing, 1 all of it.
    pub through_walls: f32,
}

impl Default for Attenuation {
    fn default() -> Self {
        Self {
            shape: SoundShape::Sphere { radius: 1.0 },
            falloff: 12.0,
            curve: FalloffCurve::Natural,
            through_walls: 0.35,
        }
    }
}

impl Attenuation {
    /// Volume at `listener`, and the nearest point of the shape.
    pub fn at(&self, place: &Isometry3d, listener: Vec3) -> (f32, Vec3) {
        let center = Vec3::from(place.translation);
        let nearest = match self.shape {
            SoundShape::Sphere { radius } => {
                center + (listener - center).clamp_length_max(radius.max(0.0))
            }
            SoundShape::Box { size } => {
                let half = Vec3::from(size).abs() / 2.0;
                let local = place.rotation.inverse() * (listener - center);
                center + place.rotation * local.clamp(-half, half)
            }
        };
        let left = 1.0 - nearest.distance(listener) / self.falloff.max(0.01);
        let left = left.clamp(0.0, 1.0);
        let gain = match self.curve {
            FalloffCurve::Linear => left,
            FalloffCurve::Natural => left * left,
            FalloffCurve::Steep => left.powi(4),
        };
        (gain, nearest)
    }
}

/// A sound and how it plays. On a level object it starts with the game, and
/// the events "play" and "stop" control it.
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, from = "SavedSound")]
pub struct SoundSource {
    /// A file in `assets/`, or a folder: then a random one from it each time.
    pub sound: String,
    /// 1 is as recorded.
    pub volume: f32,
    /// Also the speed.
    pub pitch: f32,
    /// Random difference each time: 0.1 is up to 10% more or less.
    pub vary_volume: f32,
    pub vary_pitch: f32,
    pub looping: bool,
    /// Silence between repeats if it loops: random between these, in seconds.
    pub pause: [f32; 2],
    /// Starts when play starts.
    pub auto_play: bool,
    /// Seconds to fade in and out.
    pub fade: f32,
    /// The sound group it plays in, by its name (Project Settings > Sound):
    /// its volume, reverb, whether it's outdoors and whether it plays while the
    /// game is paused. Empty: the project's Default Group. Unreal: a sound's Sound Class.
    pub group: String,
    /// `None` is equally loud everywhere: music, wind outside.
    pub attenuation: Option<Attenuation>,
}

/// A [`SoundSource`] as levels save it, also as they did before a game listed
/// its own groups (`bus: Ambience` is the group "Ambience").
#[derive(Deserialize)]
#[serde(default)]
struct SavedSound {
    sound: String,
    volume: f32,
    pitch: f32,
    vary_volume: f32,
    vary_pitch: f32,
    looping: bool,
    pause: [f32; 2],
    auto_play: bool,
    fade: f32,
    group: String,
    /// Before: one of the engine's five groups (written without `Some`).
    #[serde(deserialize_with = "old_group")]
    bus: Option<OldGroup>,
    attenuation: Option<Attenuation>,
}

impl Default for SavedSound {
    fn default() -> Self {
        let s = SoundSource::default();
        Self {
            sound: s.sound,
            volume: s.volume,
            pitch: s.pitch,
            vary_volume: s.vary_volume,
            vary_pitch: s.vary_pitch,
            looping: s.looping,
            pause: s.pause,
            auto_play: s.auto_play,
            fade: s.fade,
            group: s.group,
            bus: None,
            attenuation: s.attenuation,
        }
    }
}

fn old_group<'de, D: serde::Deserializer<'de>>(read: D) -> Result<Option<OldGroup>, D::Error> {
    OldGroup::deserialize(read).map(Some)
}

impl From<SavedSound> for SoundSource {
    fn from(saved: SavedSound) -> Self {
        let old = saved.bus.map(|bus| format!("{bus:?}")).unwrap_or_default();
        Self {
            sound: saved.sound,
            volume: saved.volume,
            pitch: saved.pitch,
            vary_volume: saved.vary_volume,
            vary_pitch: saved.vary_pitch,
            looping: saved.looping,
            pause: saved.pause,
            auto_play: saved.auto_play,
            fade: saved.fade,
            group: if saved.group.is_empty() { old } else { saved.group },
            attenuation: saved.attenuation,
        }
    }
}

impl Default for SoundSource {
    fn default() -> Self {
        Self {
            sound: String::new(),
            volume: 1.0,
            pitch: 1.0,
            vary_volume: 0.0,
            vary_pitch: 0.0,
            looping: false,
            pause: [0.0; 2],
            auto_play: true,
            fade: 0.0,
            group: String::new(),
            attenuation: Some(Attenuation::default()),
        }
    }
}

impl SoundSource {
    /// Once, with a little variation.
    pub fn once(sound: impl Into<String>) -> Self {
        Self { sound: sound.into(), vary_volume: 0.1, vary_pitch: 0.05, ..default() }
    }

    /// All the time, for placing in a level (in the project's Default Group,
    /// until another is chosen).
    pub fn ambient(sound: impl Into<String>) -> Self {
        Self { sound: sound.into(), looping: true, fade: 0.5, ..default() }
    }

    /// One file, over and over without a gap: round its loop region, if its import
    /// settings have one.
    fn seamless(&self) -> bool {
        self.looping && self.pause[1] <= 0.0 && is_sound_file(&self.sound)
    }
}

/// What a character's steps on this object sound like: a sound file or, better,
/// a folder of them.
#[derive(Component, Clone, Debug, PartialEq)]
pub struct Footsteps(pub String);

// ---------------------------------------------------------------------------
// Playing
// ---------------------------------------------------------------------------

/// Where a sound comes from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SoundPlace {
    /// Nowhere in particular.
    Everywhere,
    At(Vec3),
    /// Follows an object.
    On(Entity),
}

/// What reaches the player's ears.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Heard {
    pub gain: f32,
    /// -1 left, 1 right.
    pub pan: f32,
    /// Higher tones than this are gone, in hertz. Walls swallow them.
    pub cutoff: f32,
}

const ALL_TONES: f32 = 20_000.0;
const BEHIND_WALL: f32 = 700.0;

/// A sound that is playing.
#[derive(Component)]
pub struct Voice {
    sound: SoundSource,
    place: SoundPlace,
    /// Follows the settings of the [`SoundSource`] it came from.
    placed: bool,
    last_place: Isometry3d,
    file: Handle<SoundFile>,
    /// Seconds into the file.
    age: f32,
    /// Where in its file it was started ([`play_from`]).
    start: f32,
    /// Seconds until the next repeat.
    wait: f32,
    /// Goes up with every repeat.
    round: u32,
    vary_volume: f32,
    vary_pitch: f32,
    /// 0 to 1.
    fade: f32,
    /// Seconds to fade out in.
    stopping: Option<f32>,
    /// What game code turned it to ([`Voice::set_volume`]), times its sound's own.
    adjust: Fade,
    /// 0 to 1: a wall is in between. `None` until first checked.
    walls: Option<f32>,
    /// The game is paused, and this waits where it is, silent, until it goes on:
    /// its group doesn't play then (`ProjectSoundGroup::plays_while_paused`), or
    /// the game is held by a tool.
    waits: bool,
    pub heard: Heard,
}

impl Voice {
    fn speed(&self) -> f32 {
        (self.sound.pitch * self.vary_pitch).max(0.01)
    }

    /// Fades out, then it's gone.
    pub fn stop(&mut self, seconds: f32) {
        self.stopping.get_or_insert(seconds);
    }

    /// Brings its volume to `volume` (0 or more, times its sound's own) over
    /// `seconds`, from where it is now; at once for 0 seconds. At 0 it's silent but
    /// goes on, heard again from where it has got to: one of a piece's layers, kept
    /// in step with the others. A fade out still fades it from there. Unreal:
    /// `UAudioComponent::AdjustVolume`.
    pub fn set_volume(&mut self, volume: f32, seconds: f32) {
        let volume = if volume.is_finite() { volume.max(0.0) } else { 1.0 };
        self.adjust.to(volume, seconds);
    }

    /// The volume game code turned it to, where it has got to; 1 if never. For the
    /// engine and tests, as [`Voice::source`].
    pub fn volume(&self) -> f32 {
        self.adjust.now
    }

    /// The sound this plays (its file or folder).
    pub fn sound(&self) -> &str {
        &self.sound.sound
    }

    /// It's one the mixer may play now: loud enough, not waiting to repeat or
    /// for a pause to end. The loudest [`mixer::MAX_AUDIBLE`] of these are heard.
    pub fn is_heard(&self) -> bool {
        self.heard.gain > mixer::INAUDIBLE && self.wait <= 0.0 && !self.waits
    }

    /// The settings it plays with, as it was started. For the engine and
    /// tests, not game code (C++ has no voices to read).
    pub fn source(&self) -> &SoundSource {
        &self.sound
    }

    /// Where it comes from. For the engine and tests, as [`Voice::source`].
    pub fn place(&self) -> SoundPlace {
        self.place
    }

    /// It fades out, and then it's gone.
    pub fn is_stopping(&self) -> bool {
        self.stopping.is_some()
    }

    /// Where it is in its file now, in seconds: round its loop region the way it's heard.
    /// For tools (the editor's Sound tab) and tests, as [`Voice::source`]. Unreal: what
    /// `UAudioComponent::OnAudioPlaybackPercent` tells.
    pub fn time(&self) -> f32 {
        self.age
    }

    /// Its file, loaded or not.
    pub(crate) fn file(&self) -> &Handle<SoundFile> {
        &self.file
    }

    /// Seconds of its file heard each second: its pitch and variation.
    pub(crate) fn file_speed(&self) -> f32 {
        self.speed()
    }
}

/// Starts a sound. `None` if there is no such file.
pub fn play(world: &mut World, sound: SoundSource, place: SoundPlace) -> Option<Entity> {
    play_from(world, sound, place, 0.0)
}

/// Starts a sound `seconds` into its file (past its end: none of it is heard, unless it
/// loops), as [`play`]. The editor's Sound tab plays a sound from where it's clicked;
/// game code has it as `sound.play_from`. Unreal: `UAudioComponent::Play(StartTime)`.
pub fn play_from(world: &mut World, sound: SoundSource, place: SoundPlace, seconds: f32) -> Option<Entity> {
    let mut picker = world.resource_mut::<SoundPicker>();
    let path = picker.file(&sound.sound)?;
    let [min, max] = sound.pause;
    // Something that only sounds now and then doesn't start with the game.
    let wait = if sound.looping { min + (max - min).max(0.0) * picker.random() } else { 0.0 };
    let (vary_volume, vary_pitch) = (picker.vary(sound.vary_volume), picker.vary(sound.vary_pitch));
    let placed = match place {
        SoundPlace::On(source) => world.get::<SoundSource>(source) == Some(&sound),
        _ => false,
    };
    let voice = Voice {
        file: world.resource::<AssetServer>().load(path),
        fade: if sound.fade > 0.0 { 0.0 } else { 1.0 },
        sound,
        place,
        placed,
        last_place: Isometry3d::IDENTITY,
        age: seconds.max(0.0),
        start: seconds.max(0.0),
        wait,
        round: 0,
        vary_volume,
        vary_pitch,
        stopping: None,
        adjust: Fade::FULL,
        walls: None,
        waits: false,
        heard: Heard { gain: 0.0, pan: 0.0, cutoff: ALL_TONES },
    };
    Some(world.spawn((Name::new("Sound"), voice)).id())
}

/// How long the old level's sounds take to fade as another opens while playing.
const CLOSED_LEVEL_FADE: f32 = 0.3;

/// Another level opens while playing: every sound fades out but those placed on, or
/// made by the class of, an object kept across levels (music a kept object plays goes
/// on). Unreal: `OpenLevel` stopping the old world's sounds.
fn stop_closed_levels_voices(world: &mut World) {
    let mut voices = world.query::<(Entity, &Voice, Option<&crate::level::opening::MadeBy>)>();
    let going: Vec<Entity> = voices
        .iter(world)
        .filter(|(_, voice, made_by)| {
            let on = match voice.place {
                SoundPlace::On(object) => Some(object),
                _ => None,
            };
            let kept = |e: Entity| crate::level::opening::is_kept(world, e);
            !(on.is_some_and(kept) || made_by.is_some_and(|by| kept(by.0)))
        })
        .map(|(e, _, _)| e)
        .collect();
    for e in going {
        if let Some(mut voice) = world.get_mut::<Voice>(e) {
            voice.stop(CLOSED_LEVEL_FADE);
        }
    }
}

/// Starts a placed sound, unless it's playing.
pub fn start_source(world: &mut World, source: Entity) {
    let Some(sound) = world.get::<SoundSource>(source).cloned() else {
        return;
    };
    let mut voices = world.query::<&Voice>();
    let playing = voices
        .iter(world)
        .any(|v| v.place == SoundPlace::On(source) && v.placed && v.stopping.is_none());
    // One that doesn't loop can overlap itself.
    if !(playing && sound.looping) {
        play(world, sound, SoundPlace::On(source));
    }
}

/// `what` itself if it's a voice, else the voices that come from it.
pub(crate) fn voices_of(world: &mut World, what: Entity) -> Vec<Entity> {
    if world.get::<Voice>(what).is_some() {
        return vec![what];
    }
    let mut voices = world.query::<(Entity, &Voice)>();
    voices.iter(world).filter(|(_, v)| v.place == SoundPlace::On(what)).map(|(e, _)| e).collect()
}

/// Stops everything that comes from an object.
pub fn stop_source(world: &mut World, source: Entity, fade: Option<f32>) {
    let mut voices = world.query::<&mut Voice>();
    for mut voice in voices.iter_mut(world) {
        if voice.place == SoundPlace::On(source) {
            let fade = fade.unwrap_or(voice.sound.fade);
            voice.stop(fade);
        }
    }
}

pub fn stop_everything(mut commands: Commands, mut voices: Query<(Entity, &mut Voice)>) {
    for (entity, mut voice) in &mut voices {
        if voice.waits {
            // Silent since the pause: not heard again to fade out.
            commands.entity(entity).despawn();
            continue;
        }
        // Also what was already fading out slowly.
        voice.stopping = Some(0.1);
    }
}

/// A placed sound had its chance to start by itself.
#[derive(Component)]
struct Started;

fn start_sources(
    world: &mut World,
    new: &mut QueryState<(Entity, &SoundSource), Without<Started>>,
) {
    let new: Vec<_> = new.iter(world).map(|(e, s)| (e, s.auto_play)).collect();
    for (source, auto_play) in new {
        world.entity_mut(source).insert(Started);
        if auto_play {
            start_source(world, source);
        }
    }
}

fn forget_started(mut commands: Commands, started: Query<Entity, With<Started>>) {
    for source in &started {
        commands.entity(source).remove::<Started>();
    }
}

fn play_on_events(world: &mut World) {
    for (target, event) in due_events(world) {
        // Not one its class answers itself (`engine_answers`).
        if world.get::<SoundSource>(target).is_none() || !engine_answers(world, target, &event) {
            continue;
        }
        match event.as_str() {
            "play" => start_source(world, target),
            "stop" => stop_source(world, target, None),
            _ => {}
        }
    }
}

/// Where sounds are heard from: the view that's shown, the player's or the one a
/// tool detached from them.
#[derive(SystemParam)]
struct Listeners<'w, 's> {
    players: Query<'w, 's, &'static GlobalTransform, With<PlayerCamera>>,
    detached: Query<'w, 's, &'static GlobalTransform, With<DetachedView>>,
}

impl Listeners<'_, '_> {
    fn ears(&self) -> GlobalTransform {
        self.detached.iter().next().or_else(|| self.players.iter().next()).copied().unwrap_or_default()
    }
}

/// A sound's file was read again (changed while the editor runs): what plays of it goes
/// on from where it is, in the new one.
fn hear_changed_files(mut events: EventReader<AssetEvent<SoundFile>>, mut voices: Query<&mut Voice>) {
    for event in events.read() {
        let AssetEvent::Modified { id } = event else { continue };
        for mut voice in voices.iter_mut().filter(|voice| voice.file.id() == *id) {
            voice.round += 1; // the mixer starts it again
        }
    }
}

/// Moves towards a value, never past it.
fn approach(value: f32, target: f32, step: f32) -> f32 {
    value + (target - value).clamp(-step, step)
}

#[allow(clippy::too_many_arguments)]
fn update_voices(
    mut commands: Commands,
    clock: FrameClock,
    files: Res<Assets<SoundFile>>,
    server: Res<AssetServer>,
    mode: Res<State<EngineMode>>,
    mut picker: ResMut<SoundPicker>,
    mut voices: Query<(Entity, &mut Voice)>,
    objects: Query<(&GlobalTransform, Option<&SoundSource>)>,
    listeners: Listeners,
    characters: Query<&CharacterMotion>,
    solid: SpatialQuery,
    acoustics: Res<Acoustics>,
    project: Option<Res<ProjectSettings>>,
) {
    let ears = listeners.ears();
    // What blocks Sight muffles sound (Unreal's occlusion goes by Visibility too).
    let bodies = SpatialQueryFilter::from_mask(crate::collision::SIGHT_LAYER).with_excluded_entities(characters.iter().map(|c| c.body));
    for (entity, mut voice) in &mut voices {
        let voice = &mut *voice;
        match voice.place {
            SoundPlace::On(object) => match objects.get(object) {
                Ok((transform, source)) => {
                    voice.last_place = transform.to_isometry();
                    if let (true, Some(source)) = (voice.placed, source) {
                        // Another file: start over.
                        if source.sound != voice.sound.sound {
                            voice.stop(0.05);
                        } else if voice.sound != *source {
                            voice.sound = source.clone();
                        }
                    }
                }
                // Destroyed. A short sound it made can finish.
                Err(_) if voice.placed || voice.sound.looping => voice.stop(0.1),
                Err(_) => {}
            },
            SoundPlace::At(point) => voice.last_place = Isometry3d::from_translation(point),
            SoundPlace::Everywhere => {}
        }

        // Time: the game's, but a group's that plays while it's paused goes on then.
        let plays_paused = || project.as_ref().and_then(|p| p.sound.find_group(&voice.sound.group)).is_some_and(|g| g.plays_while_paused);
        voice.waits = clock.is_held() || clock.is_paused() && !plays_paused();
        let dt = if voice.waits { 0.0 } else { clock.seconds() };
        voice.adjust.step(dt);
        if let Some(seconds) = voice.stopping {
            voice.fade = approach(voice.fade, 0.0, dt / seconds.max(1e-3));
            if voice.fade <= 0.0 {
                commands.entity(entity).despawn();
                continue;
            }
        }
        if voice.wait > 0.0 {
            voice.wait -= dt;
            voice.heard.gain = 0.0;
            continue;
        }
        let Some(file) = files.get(&voice.file) else {
            if server.get_load_state(&voice.file).is_some_and(|s| s.is_failed()) {
                commands.entity(entity).despawn();
            }
            continue;
        };
        if voice.stopping.is_none() {
            voice.fade = approach(voice.fade, 1.0, dt / voice.sound.fade.max(1e-3));
        }
        voice.age += dt * voice.speed();
        let length = file.seconds().max(0.01);
        // Round its loop region, where it has one, as the mixer has it go.
        if let Some(region) = file.loop_region().filter(|_| voice.sound.seamless()) {
            voice.age = region.wrap(f64::from(voice.age)) as f32;
        } else if voice.age >= length {
            if voice.sound.seamless() {
                voice.age %= length;
            } else if voice.sound.looping {
                let Some(path) = picker.file(&voice.sound.sound) else {
                    commands.entity(entity).despawn();
                    continue;
                };
                let [min, max] = voice.sound.pause;
                voice.file = server.load(path);
                voice.wait = min + (max - min).max(0.0) * picker.random();
                voice.vary_volume = picker.vary(voice.sound.vary_volume);
                voice.vary_pitch = picker.vary(voice.sound.vary_pitch);
                (voice.age, voice.start) = (0.0, 0.0);
                voice.round += 1;
            } else {
                commands.entity(entity).despawn();
                continue;
            }
        }

        // Place.
        let mut heard = Heard {
            gain: voice.sound.volume * voice.vary_volume * voice.fade * voice.fade * voice.adjust.now,
            pan: 0.0,
            cutoff: ALL_TONES,
        };
        let attenuation = voice.sound.attenuation.filter(|_| voice.place != SoundPlace::Everywhere);
        if let Some(attenuation) = attenuation {
            let (gain, nearest) = attenuation.at(&voice.last_place, ears.translation());
            heard.gain *= gain;
            let way = nearest - ears.translation();
            let distance = way.length();
            // Very close by it's all around.
            heard.pan = ears.right().dot(way.normalize_or_zero()) * 0.8 * distance.min(1.0);

            let through = attenuation.through_walls.clamp(0.0, 1.0);
            if through < 1.0 && gain > 0.0 && *mode.get() == EngineMode::Playing {
                // Not what it's inside of, like a fridge.
                let reach = distance - 0.6;
                let blocked = match Dir3::new(way) {
                    Ok(direction) if reach > 0.0 => solid
                        .cast_ray(ears.translation(), direction, reach, true, &bodies)
                        .is_some(),
                    _ => false,
                };
                let target = f32::from(blocked);
                let walls = approach(voice.walls.unwrap_or(target), target, dt * 5.0);
                voice.walls = Some(walls);
                heard.gain *= 1.0 + (through - 1.0) * walls;
                heard.cutoff = ALL_TONES * (BEHIND_WALL / ALL_TONES).powf(walls);
            }
        }
        // Music and the like aren't in the world; wind and rain are outside.
        let outdoors = || project.as_ref().is_some_and(|p| p.sound.group(&voice.sound.group).outdoors);
        heard.gain *= match voice.place {
            SoundPlace::Everywhere if outdoors() => acoustics.from_outside(None),
            SoundPlace::Everywhere => 1.0,
            _ => acoustics.from_outside(Some(voice.last_place.translation.into())),
        };
        voice.heard = heard;
    }
}

/// Moves the groups' volumes game code set towards theirs, and ducks the groups
/// that groups with heard sounds duck (Project Settings > Sound), each at its pace.
fn mix_groups(clock: FrameClock, project: Option<Res<ProjectSettings>>, voices: Query<&Voice>, mut mix: ResMut<SoundGroupLevels>) {
    let dt = clock.seconds();
    let sound = project.as_ref().map(|p| &p.sound);
    // The groups with a sound heard now.
    let heard: Vec<&str> = match sound {
        Some(sound) if sound.groups.iter().any(|g| !g.ducking.is_off()) => voices
            .iter()
            .filter(|v| v.heard.gain > mixer::INAUDIBLE && v.wait <= 0.0 && !v.waits)
            .map(|v| sound.group_name(&v.sound.group))
            .collect(),
        _ => Vec::new(),
    };
    // What each ducked group goes down to, how fast, and how fast it comes back.
    let mut wanted: HashMap<&str, (f32, f32, f32)> = HashMap::new();
    for group in sound.into_iter().flat_map(|s| &s.groups) {
        let name = group.name.trim();
        if name.is_empty() || !heard.contains(&name) {
            continue;
        }
        let ducking = &group.ducking;
        let volume = crate::project::clamp_group_volume(ducking.volume);
        let rate = |seconds: f32| (1.0 - volume) / seconds.max(1e-6);
        for other in ducking.groups.iter().map(|g| g.trim()).filter(|g| !g.is_empty() && *g != name) {
            let lowest = wanted.entry(other).or_insert((1.0, 0.0, 0.0));
            if volume < lowest.0 || lowest.1 == 0.0 {
                *lowest = (volume, rate(ducking.fade_in), rate(ducking.fade_out));
            }
        }
    }
    let mix = &mut *mix;
    for (name, fade) in &mut mix.ducked {
        if !wanted.contains_key(name.as_str()) {
            fade.target = 1.0; // back, at the pace it was given
        }
    }
    for (name, (volume, down, up)) in wanted {
        let fade = mix.ducked.entry(name.to_owned()).or_insert(Fade::FULL);
        (fade.target, fade.down, fade.up) = (volume, down, up);
    }
    for fade in mix.set.values_mut().chain(mix.ducked.values_mut()) {
        fade.step(dt);
    }
    mix.ducked.retain(|_, fade| !fade.is_full());
}

fn forget_mix(mut mix: ResMut<SoundGroupLevels>) {
    *mix = default();
}

// ---------------------------------------------------------------------------
// Footsteps
// ---------------------------------------------------------------------------

/// How far a character has walked since its last step.
#[derive(Component)]
struct Stride {
    last: Vec3,
    walked: f32,
    in_air: bool,
}

#[allow(clippy::type_complexity)]
fn footsteps(
    mut commands: Commands,
    solid: SpatialQuery,
    mut characters: Query<(
        Entity,
        &Transform,
        &Character,
        &CharacterMotion,
        Option<&mut Stride>,
    )>,
    owners: Query<&ColliderOwner>,
    surfaces: Query<&Footsteps>,
    parents: Query<&ChildOf>,
    layers: Query<&CollisionLayers>,
) {
    for (entity, transform, character, motion, stride) in &mut characters {
        let feet = transform.translation;
        let Some(mut stride) = stride else {
            commands.entity(entity).insert(Stride { last: feet, walked: 0.0, in_air: true });
            continue;
        };
        let moved = (feet - stride.last).with_y(0.0).length();
        stride.last = feet;
        if !motion.grounded {
            stride.in_air = true;
            continue;
        }
        let landed = std::mem::take(&mut stride.in_air);
        let speed = motion.velocity.with_y(0.0).length();
        if speed < 0.1 {
            // The first step comes soon after starting to walk.
            stride.walked = character.step_length(speed) * 0.6;
        } else if moved < 1.0 {
            stride.walked += moved; // more is a teleport
        }
        if !landed && stride.walked < character.step_length(speed) {
            continue;
        }
        stride.walked = 0.0;

        // What is it standing on?
        // What it can stand on: what its collision filter and the other's both block.
        let mine = layers.get(motion.body).copied().unwrap_or_default();
        let filter = SpatialQueryFilter::from_mask(mine.filters).with_excluded_entities([motion.body]);
        let stands_on = |e: Entity| layers.get(e).is_ok_and(|theirs| (theirs.filters & mine.memberships) != LayerMask::NONE);
        let Some(hit) = solid.cast_ray_predicate(feet + Vec3::Y * 0.3, Dir3::NEG_Y, 0.8, true, &filter, &stands_on) else {
            continue;
        };
        let Ok(owner) = owners.get(hit.entity) else {
            continue;
        };
        let surface = std::iter::once(owner.0)
            .chain(parents.iter_ancestors(owner.0))
            .find_map(|e| surfaces.get(e).ok());
        let Some(Footsteps(sound)) = surface else {
            continue;
        };
        let sound = SoundSource {
            volume: character.step_volume * (0.35 + speed * 0.08).min(1.0),
            vary_volume: 0.2,
            vary_pitch: 0.08,
            ..SoundSource::once(sound.clone())
        };
        commands.queue(move |world: &mut World| {
            play(world, sound, SoundPlace::At(feet));
        });
    }
}
