//! Plays [`Voice`]s on the sound card, with the `kira` library.
//!
//! Master > one track per sound group (Project Settings > Sound), made when a
//! sound first plays in it > one track per voice, with a filter.

use std::collections::HashMap;

use bevy::prelude::*;
use kira::{
    backend::Backend,
    effect::{
        filter::{FilterBuilder, FilterHandle},
        reverb::{ReverbBuilder, ReverbHandle},
    },
    sound::{static_sound::StaticSoundHandle, streaming::StreamingSoundHandle, FromFileError},
    track::{SendTrackBuilder, SendTrackHandle, TrackBuilder, TrackHandle},
    AudioManager, AudioManagerSettings, Decibels, DefaultBackend, Mix, Tween,
};

use super::{mix_groups, streamed, zone::Acoustics, SoundData, SoundFile, SoundGroupLevels, SoundVolumes, Voice};
use crate::{
    project::{ProjectSettings, ProjectSound},
    settings::{PlayerVolumes, UserSettings},
};

/// More than this at once can't be told apart: the quieter ones aren't played.
pub const MAX_AUDIBLE: usize = 32;
/// Quieter than this isn't played.
pub(super) const INAUDIBLE: f32 = 0.001;

pub struct MixerPlugin;

impl Plugin for MixerPlugin {
    fn build(&self, app: &mut App) {
        match Mixer::<DefaultBackend>::new(default()) {
            Ok(mixer) => {
                app.insert_non_send_resource(mixer)
                    .add_systems(PostUpdate, mix::<DefaultBackend>.after(mix_groups));
            }
            Err(e) => warn!("No sound: {e}"),
        }
    }
}

pub(super) struct Mixer<B: Backend> {
    pub manager: AudioManager<B>,
    /// By the group's name ("" for sounds in none).
    groups: HashMap<String, TrackHandle>,
    playing: HashMap<Entity, Playing>,
    /// What the volumes were last set from.
    volumes: Option<(SoundVolumes, ProjectSound, SoundGroupLevels, PlayerVolumes)>,
    /// Only the echo of what's sent to it.
    echo: SendTrackHandle,
    room: ReverbHandle,
    acoustics: Acoustics,
}

/// A sound on its track, however its file is unpacked.
enum Sounding {
    Decoded(StaticSoundHandle),
    Streamed(StreamingSoundHandle<FromFileError>),
}

/// The same asked of either.
macro_rules! of_either {
    ($sounding:expr, $sound:ident => $do:expr) => {
        match $sounding {
            Sounding::Decoded($sound) => $do,
            Sounding::Streamed($sound) => $do,
        }
    };
}

impl Sounding {
    fn pause(&mut self) {
        of_either!(self, sound => sound.pause(smooth()))
    }

    fn resume(&mut self) {
        of_either!(self, sound => sound.resume(smooth()))
    }

    fn stop(&mut self) {
        of_either!(self, sound => sound.stop(smooth()))
    }

    fn set(&mut self, volume: Decibels, pan: f32, speed: f64) {
        of_either!(self, sound => {
            sound.set_volume(volume, smooth());
            sound.set_panning(pan, smooth());
            sound.set_playback_rate(speed, smooth());
        })
    }
}

struct Playing {
    round: u32,
    sound: Sounding,
    filter: FilterHandle,
    /// Dropping it removes the track, once the sound is done.
    track: TrackHandle,
    /// Last sent to the echo.
    reverb: f32,
    /// The group whose track it's on.
    group: String,
    /// Waits with the paused game.
    paused: bool,
}

impl<B: Backend> Mixer<B> {
    pub fn new(settings: AudioManagerSettings<B>) -> Result<Self, String>
    where
        B::Error: std::fmt::Debug,
    {
        let mut manager = AudioManager::new(settings).map_err(|e| format!("{e:?}"))?;
        let mut echo = SendTrackBuilder::new();
        let room = echo.add_effect(ReverbBuilder::new().mix(Mix::WET));
        let echo = manager.add_send_track(echo).map_err(|e| e.to_string())?;
        let (playing, acoustics) = (default(), default());
        Ok(Self { manager, groups: HashMap::new(), playing, volumes: None, echo, room, acoustics })
    }
}

fn decibels(gain: f32) -> Decibels {
    if gain <= INAUDIBLE {
        Decibels::SILENCE
    } else {
        Decibels(20.0 * gain.log10())
    }
}

/// The groups' volumes all come from.
struct GroupVolumes<'a> {
    project: &'a ProjectSound,
    volumes: &'a SoundVolumes,
    mix: &'a SoundGroupLevels,
    player: &'a PlayerVolumes,
}

impl GroupVolumes<'_> {
    /// A group's volume: its own in the project, times what's set while working,
    /// what game code and ducking set while playing, and the player's.
    fn of(&self, name: &str) -> f32 {
        self.project.group(name).volume * self.volumes.group(name) * self.mix.of(name) * self.player.group(name)
    }
}

/// Long enough to hide the steps between frames.
fn smooth() -> Tween {
    Tween { duration: std::time::Duration::from_millis(40), ..default() }
}

pub(super) fn mix<B: Backend>(
    mut mixer: NonSendMut<Mixer<B>>,
    volumes: Res<SoundVolumes>,
    mix: Res<SoundGroupLevels>,
    voices: Query<(Entity, &Voice)>,
    files: Res<Assets<SoundFile>>,
    acoustics: Res<Acoustics>,
    project: Option<Res<ProjectSettings>>,
    settings: Option<Res<UserSettings>>,
) {
    let mixer = &mut *mixer;
    let project = project.map(|p| p.sound.clone()).unwrap_or_default();
    let player = settings.map(|s| s.applied_volumes().clone()).unwrap_or_default();
    let (volumes, mix) = (&*volumes, &*mix);
    let groups = GroupVolumes { project: &project, volumes, mix, player: &player };
    if mixer.volumes.as_ref().is_none_or(|(v, p, m, pl)| v != volumes || *p != project || m != mix || *pl != player) {
        mixer.manager.main_track().set_volume(decibels(volumes.master * player.master), smooth());
        for (name, track) in &mut mixer.groups {
            track.set_volume(decibels(groups.of(name)), smooth());
        }
        mixer.volumes = Some((volumes.clone(), project.clone(), mix.clone(), player.clone()));
    }

    if mixer.acoustics != *acoustics {
        if acoustics.reverb > 0.0 {
            // At 1 it would never end.
            mixer.room.set_feedback(f64::from(acoustics.room.clamp(0.0, 0.97)), smooth());
            mixer.room.set_damping(f64::from(acoustics.soft.clamp(0.0, 1.0)), smooth());
        }
        mixer.acoustics = acoustics.clone();
    }

    let mut audible: Vec<(Entity, &Voice, &SoundFile)> = voices
        .iter()
        .filter(|(_, v)| v.heard.gain > INAUDIBLE && v.wait <= 0.0 && !v.waits)
        .filter_map(|(e, v)| Some((e, v, files.get(&v.file)?)))
        .collect();
    audible.sort_by(|a, b| b.1.heard.gain.total_cmp(&a.1.heard.gain));
    audible.truncate(MAX_AUDIBLE);

    mixer.playing.retain(|entity, playing| {
        // The game is paused: this stays where it is, and takes no other's place.
        if voices.get(*entity).is_ok_and(|(_, v)| v.waits) {
            if !playing.paused {
                playing.sound.pause();
                playing.paused = true;
            }
            return true;
        }
        let keep = audible.iter().any(|(e, v, _)| e == entity && v.round == playing.round);
        if !keep {
            playing.sound.stop();
        }
        keep
    });

    for (entity, voice, file) in audible {
        let heard = voice.heard;
        let group = project.group(&voice.sound.group);
        let reverb = if group.reverb { acoustics.reverb } else { 0.0 };
        // Moved to another group: on again, in that one's track.
        if mixer.playing.get(&entity).is_some_and(|p| p.group != group.name) {
            if let Some(mut moved) = mixer.playing.remove(&entity) {
                moved.sound.stop();
            }
        }
        if let Some(playing) = mixer.playing.get_mut(&entity) {
            if std::mem::take(&mut playing.paused) {
                playing.sound.resume();
            }
            playing.sound.set(decibels(heard.gain), heard.pan, f64::from(voice.speed()));
            playing.filter.set_cutoff(f64::from(heard.cutoff), smooth());
            if playing.reverb != reverb {
                // Fails only if the voice wasn't made with it, and all are.
                let _ = playing.track.set_send(&mixer.echo, decibels(reverb), smooth());
                playing.reverb = reverb;
            }
            continue;
        }
        // New, or it came back within earshot: then not from the beginning.
        let mut builder = TrackBuilder::new().persist_until_sounds_finish(true).with_send(&mixer.echo, decibels(reverb));
        let filter = builder.add_effect(FilterBuilder::new().cutoff(f64::from(heard.cutoff)));
        let group_track = match mixer.groups.entry(group.name.clone()) {
            std::collections::hash_map::Entry::Occupied(track) => track.into_mut(),
            std::collections::hash_map::Entry::Vacant(new) => {
                let volume = decibels(groups.of(&group.name));
                let Ok(track) = mixer.manager.add_sub_track(TrackBuilder::new().volume(volume)) else {
                    continue;
                };
                if !group.name.is_empty() && !project.groups.is_empty() && project.find_group(&group.name).is_none() {
                    warn!("No sound group called \"{}\" in Project Settings > Sound: played at full volume", group.name);
                }
                new.insert(track)
            }
        };
        let Ok(mut track) = group_track.add_sub_track(builder) else {
            continue;
        };
        // Not from the beginning if it came back (or changed group) after a while, or was
        // started further on.
        macro_rules! set_up {
            ($data:expr) => {{
                let mut data = $data
                    .volume(decibels(heard.gain))
                    .panning(heard.pan)
                    .playback_rate(f64::from(voice.speed()));
                if voice.age > 0.1 || voice.start > 0.0 {
                    data = data.start_position(f64::from(voice.age)).fade_in_tween(smooth());
                }
                if voice.sound.seamless() {
                    data = match file.loop_region() {
                        Some(region) => data.loop_region(region.start..region.end),
                        None => data.loop_region(..),
                    };
                }
                data
            }};
        }
        let sound = match &file.data {
            SoundData::Decoded(data) => track.play(set_up!(data)).ok().map(Sounding::Decoded),
            SoundData::Packed { bytes, .. } => streamed(bytes).ok().and_then(|data| track.play(set_up!(data)).ok()).map(Sounding::Streamed),
        };
        if let Some(sound) = sound {
            mixer.playing.insert(
                entity,
                Playing { round: voice.round, sound, filter, track, reverb, group: group.name, paused: false },
            );
        }
    }
}
