# Sound

Goal: sound as complete as in Unreal for a horror game, set up in the editor from
files in `assets/Sounds`, with code for what the editor can't do. How to use it:
[CODING.md, Sound](../CODING.md#sound).

Rule: **no sound is named in Rust code.** Sounds are chosen in the editor: on a
placed sound, on a floor, or in a field of a class.

| Unreal | Here |
|---|---|
| Sound Wave | a file in `assets/Sounds` (.wav, .ogg, .mp3, .flac) |
| Ambient Sound | a placed **Sound** |
| Sound Attenuation | shape, falloff, curve, through walls |
| Sound Cue with Random node | choosing a folder |
| Sound Class / Mix | the game's sound groups (Project Settings > Sound) and Tools > Sound Volumes |
| Occlusion | through walls |
| Physical Material footsteps | Footsteps on an object |
| Audio Volume (reverb) | step 3 |
| Sound Cue graph, MetaSound | step 7, if it turns out to be needed |

## 1. Foundation
- [x] Import wav, ogg, mp3, flac; listen in the Content Browser
- [x] Placed sounds: loop, fade, volume, pitch, random variation, random pauses
- [x] Attenuation: sphere or box, falloff, three curves, left and right
- [x] Walls and closed doors make it quieter and duller
- [x] Folders as random sounds that never repeat twice in a row
- [x] Groups with their own volume
- [x] The groups are the game's, in Project Settings > Sound (editor item 10)
- [x] From game code: a group's volume while playing (a players' options
      menu's sliders), in Rust and C++ together (Unreal
      `SetSoundMixClassOverride`); not part of roadmap item 23, which only
      brought existing functions to C++: `sound.set_group_volume` with a fade,
      `group_volume` (item 42 part 2)
- [x] From code: `play_sound`, `play_sound_with`, `start_sound`, `stop_sound`
- [x] Events `play` and `stop`, so an EventZone can start a sound
- [x] Door: open, close and locked sounds
- [x] Footsteps by floor, for the player and monsters

## 2. More that makes sound
- [ ] Landing, jumping, and crouching quietly (with crouch)
- [ ] Physics props: hit sounds by how hard, scraping
- [ ] Flashlight click, tape and other pick-ups: chosen in the game's classes (rule 13)
- [ ] Surface presets: one asset with footsteps, hits and scrapes per material
- [ ] Sound on any object without placing a second one
- [ ] Sound of a video on its TV

## 3. Rooms
- [x] Reverb zones: a box with presets (bathroom, hall, cellar), blended at the edges
- [x] Ambience zones: wind and rain change when you go inside
- [ ] Sound comes through the open door, not straight through the wall
- [ ] Quieter behind you, and duller far away

## 4. Music and tension
- [x] Music that crossfades, with layers for calm, tense and chase: `sound.set_volume`
      over a time, `time`, `is_playing`, `play_from` (item 42 part 2); the layers and
      switching are the game's (the Apartment's `Music`)
- [x] Stingers: a hit for a scare, with everything else going quiet for a moment: a
      group that ducks others while its sounds are heard (Project Settings > Sound >
      Ducks, item 42 part 2)
- [ ] Long files play from disk instead of memory
- [ ] Heartbeat and breathing by stamina and fear

## 5. Gameplay
- [x] Noise: `hearing.emit(at, loudness, max_range, tag)` and a listener's range, a
      class gets `on_noise_heard(noise)` (item 42 part 1); the Apartment's doors and
      steps making it, and the monster that listens (rule 13). Hits making it: a game's
      `on_hit` calling `hearing.emit`, when one needs it
- [ ] Phone, radio and tape player: a "small speaker" filter
- [x] Voice lines with subtitles (item 44 part 1: a sound's subtitle lines in its import
      settings, told to every class as `on_subtitle` as it plays; shown by the game's
      own widget; the Sound tab edits them in part 2)

## 6. Editor
- [x] Waveform and length in the Content Browser
- [x] Drag a sound into the viewport
- [ ] Attenuation presets shared by many sounds
- [ ] See while playing which sounds are heard, and why not
- [ ] Sounds on the sequencer's timeline (played by a sequence: item 44 part 1; shown and
      dragged on the Timeline: part 2)

## 7. Only if needed
- [ ] Sound graphs: combine, delay and switch sounds without code
- [ ] 3D for headphones (HRTF)
- [ ] Microphone input (*Relive the Fear*)

## Roadmap item 42 in parts (planned 2026-12-24)
Section 4's music and stingers and section 5's noise, core first (rule 15), two parts,
each built, tested, checked by eye and in the Apartment. What there was before: placed
sounds and `sound.play` / `play_with` / `start` / `fade_out`, groups with volumes in
Project Settings > Sound and Tools > Sound Volumes, fades on start and stop. Left to
other items: sight, a perception component set per character in the editor, and senses
remembered and forgotten (item 43, which hears item 42's noises); voice lines (item 44);
section 4's long files from disk (done as Unpack While Playing) and heartbeat.
- [x] **Part 1: noise and hearing** (Unreal: `AActor::MakeNoise`,
      `UAISense_Hearing::ReportNoiseEvent`, a `UPawnSensingComponent`'s hearing
      thresholds and `OnHearNoise`). Game code makes a noise with a place, a loudness
      (scaling how far it's heard), a largest range and a tag, made by itself or by
      another object: `hearing.emit`, `emit_by`. An object listens once it has a
      hearing range (`hearing.set_range`, `range`) and hears what's within its range
      times the loudness; with something solid between, only within its
      `through_walls` share of that (`set_through_walls`, `through_walls`; Unreal's
      line-of-sight threshold). Its class gets `on_noise_heard(noise)` (where, how
      loud, who made it, the tag), once per noise, never its own; in play, after the
      frame's movement, waiting while paused. Rust and C++ (C API 72). The Apartment:
      its doors and the player's steps (louder running) make noise, and the Stalker
      listens: a noise wakes it, and awake it goes to look where it heard one when it
      hasn't noticed the player (done 2026-12-24, Session 184)
- [x] **Part 2: music and stingers** (Unreal: audio components faded and adjusted,
      `UAudioComponent::AdjustVolume`, `FadeIn` / `FadeOut`, `Play(StartTime)`,
      `SetSoundMixClassOverride`, a Sound Class's passive Sound Mix for ducking). A
      voice's volume changed over a time from code (layers of one piece brought up
      and down), where it is and whether it plays, a group's volume set from code
      with a fade (section 1's open line), and a group that ducks others while it
      plays (Project Settings > Sound), for a stinger with the rest going quiet.
      Rust and C++. The Apartment: a music class of its own (game code) with calm,
      tense and chase layers kept in step and switched by what the Stalker does, and a
      stinger when it wakes; the music made by a tool script of ours (done 2026-12-24,
      Session 185: `sound.set_volume`, `is_playing`, `time`, `play_from`,
      `set_group_volume`, `group_volume`, C API 73; a group's Ducks, Ducked Volume, Duck
      Fade In and Out; `Music.cpp` going by the tags "Awake" and "Chasing" the Stalker
      gives itself, switching on the beat, its stinger ducking the layers itself, as the
      Apartment's `project.ron` has no ducking group; `tools/make_music.py`)
