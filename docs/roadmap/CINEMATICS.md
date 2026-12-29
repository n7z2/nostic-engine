# Cutscenes and story scenes

Goal: games told like *Indigo Prophecy*: movie-style cameras, split screen, acted
scenes, choices against the clock and action scenes played with buttons.

How the work is split, like in Unreal: **animation is made outside the engine**
(Blender, motion capture, Mixamo) and imported as glTF with its bones and shape
keys. **The engine arranges it**: which animation plays when, on whom, from which
camera, with which sound. Face and lip-sync animation itself is in
[ENEMIES.md](ENEMIES.md) step 1.

As rule 13 says, the engine gives the building blocks; split screen, dialogue,
quick time events and story choices are game code built from them.

## 1. Sequences (like Unreal's Sequencer)
- [x] Sequence assets: a timeline with tracks for objects and bones, saved as
      `.sequence.ron` (`anim/sequence.rs`); more kinds of tracks below
- [x] Tracks: camera cuts, object moves, animations, sounds, subtitles, events (item 44
      part 1, in the file; the Timeline shows them in part 2)
- [x] Sequence editor in the editor: scrub, play, keyframes ([EDITOR.md](EDITOR.md) 12)
- [ ] Sequencer as Unreal's: tracks added with **+ Track**, keys on a timeline you
      can drag, a curve editor, folders of tracks, a camera cut track (the Timeline tab
      with + Track, keys dragged and a Camera Cuts track done in item 44 part 2a; a curve
      editor and folders: Later)
- [x] Play from game code and events, skip, wait until done (from game code: item 44
      part 1, `sequences.play` / `pause` / `resume` / `stop` / `skip_to_end` / `set_time`,
      `on_sequence_finished`; from events: a placed Sequence Player, part 2b, its When
      Finished events sent on)
- [ ] Animations blended in and out where a sequence starts and ends
## 2. Cinematic cameras
- [ ] Camera moves: rails, dolly, follow, look at, smooth blends between cameras (the
      blends done in item 44 part 1: `camera.see_through` with a time and an ease)
- [ ] Depth of field, letterbox bars (with [UI.md](UI.md) step 5) (the bars done in item
      44 part 1: a Camera's Letterbox and Aspect ratio)
- [ ] Gameplay cameras chosen per room or zone (with [CAMERAS.md](CAMERAS.md) step 4)
## 3. Several views on screen (split screen is built from these)
- [ ] Any camera drawn into any rectangle of the screen, several at once, in an
      order, with a border; moved, resized, shown and hidden from game code and
      sequences (Unreal: viewport layouts, a scene capture shown in UMG; Unity:
      `Camera.rect`)
- [ ] Input still goes to the player whichever views are shown
- [ ] Example in the Apartment: a split-screen moment written in C++ from them
## 4. What dialogue is built from
- [x] Voice lines played with timed subtitle text, from code and sequences (item 44 part
      1: a sound's subtitle lines in its import settings, told to every class as
      `on_subtitle`; a sequence's subtitle track; edited in the Sound tab in part 2)
- [ ] Heads and eyes turned toward a point or actor, lip sync played with a voice
      line (with [ENEMIES.md](ENEMIES.md) step 1)
- [ ] Example in the Apartment: lines, choices with a timer and remembered answers
      written in game code from widgets, timers, data assets and saved values
## 5. What action scenes are built from
- [ ] Input read in time windows: press, hold, presses counted, stick directions and
      gestures (with input actions, [GAME_CODE.md](GAME_CODE.md) 4)
- [ ] Sequences that branch, jump to a point or another sequence from code, and
      wait for code
- [ ] Example in the Apartment: quick time events (prompts, mashing, failing back to
      a checkpoint) written in game code from them
## 6. What story is built from
- [ ] The player taking control of any character and giving it back (Unreal:
      `Possess` / `UnPossess`)
- [ ] Example in the Apartment: switching characters, meters such as sanity and
      scenes that branch on what you did, written in game code from saved values,
      events and sequences

## Roadmap item 44 in parts (planned 2026-12-25)
Sections 1, 2 and 4 as the item names them, core first (rule 15), three parts, each
built, tested and checked by eye. What there was before: the `Sequence` file with
object (and bone) move tracks and the editor's Sequencer tab previewing them
(`ActiveSequence`), placed Cameras (`SecurityCamera`) shown on TVs, sound groups and
`sound.play` (item 42).
- [x] **Part 1: the engine** (done 2026-12-25, Session 191). The sequence's tracks: camera
      cuts with a blend in, clips on named objects' models, sounds on objects or
      everywhere (in a sound group), subtitle lines, events sent to objects, a blend out
      (`CameraCut`, `AnimationKey`, `SoundKey`, `SubtitleKey`, `EventKey`). Playing them
      from game code (`sequences.play` / `pause` / `resume` / `stop` / `skip_to_end` /
      `set_time` / `time` / `length` / `is_playing` / `is_paused`, `on_sequence_finished`;
      Unreal `ULevelSequencePlayer`), Keep State. Seeing through a camera with blends
      (`camera.see_through`, `seen_through`; Unreal `SetViewTargetWithBlend`), a
      Camera's Letterbox and Aspect ratio in Properties (Unreal Constrain Aspect Ratio).
      Voice lines: a sound's subtitle lines in its import settings told to every class
      as it plays (`on_subtitle`, `Subtitle`; Unreal `FSubtitleCue`, `OnQueueSubtitles`).
      Rust and C++ (C API 76)
- [x] **Part 2: the Timeline tab and a placed sequence player**, in three:
  - [x] **2a: the Timeline tab and sequences in Assets** (done 2026-12-25, Session 192). The
        Sequencer tab (our name: Timeline, `crates/editor/src/timeline.rs`) as Unreal 5.8's:
        + Track (Camera Cuts, Subtitles, Sounds, an object of the level with its Move track;
        an object's + for its Animation, Sound and Events tracks), a key at the playhead
        from a track's key button or Enter, keys chosen (Ctrl / Shift for more), dragged on
        frames and deleted (Delete; a track with none chosen), a track's right-click menu,
        the chosen key's settings and the sequence's (Length, Frame Rate, Blend Out) on the
        right, the ruler's playhead, To Start, Play / Pause (Space), Stop, To End, Loop;
        written as it's let go of, its own Undo and Redo, Save As for a clip baked in
        Properties. Sequences are `.sequence.ron` files in any folder of Assets
        (`SEQUENCE_EXTENSION`; `sequences/` no longer fixed, older `.ron` ones still read),
        made with + New > Sequence, opened by a double click, followed when moved or deleted,
        their sounds corrected when those move or are replaced; Restore State (what a scrub
        moved is saved where it was, and goes back as the tab closes or Play starts)
  - [x] **2b: the preview and a placed Sequence Player** (done 2026-12-25, Session 193).
        Scrubbing or playing previews every track: the viewport through the camera cut at
        the playhead with its letterbox, blended as the game does (the eye on the Camera
        Cuts track, an x on the viewport's sign or flying the viewport go back to its own
        view; Unreal: Lock Viewport to Camera Cuts), models posed in their clips (and put
        back by Restore State), the Subtitles track's line over the picture; sounds stay
        silent. A Sequence Player object (Create > Things; Unreal: a Level Sequence Actor)
        with Sequence, Play on Start, Loop and When Finished in Properties, answering `play`,
        `pause`, `stop` and `skip` so a level starts a cutscene from a trigger with no code.
        Letterbox and Skippable left to the Camera and the game (EDITOR.md, Later)
  - [x] **2c: a sequence field and a sound's subtitle lines** (done 2026-12-25, Session
        194). A class field picking a sequence's file (`AssetKind::Sequence`, C API 77, C++
        `nos::AssetKind::Sequence`); a sound's Subtitles in the Sound tab and its import
        settings (lines added and removed, their text, Time and Seconds, drawn along its
        wave; `SubtitleLine::seconds`, older files read as before). After 2b's review: a
        Sequence Player's When Finished found as play reaches it and within a prefab spawned
        from code, as a class's event calls; F lets go of the camera cut as flying does
- [x] **Part 3: the Apartment's intro** (done 2026-12-25, Session 195). A 9 s cutscene as
      the game starts (`Cutscenes/Intro.sequence.ron`): a cut to "Intro Camera: Room" and a
      2 s blend to "Intro Camera: TV", both with Letterbox, a 1.5 s blend back; the
      player's thought "Somebody left the TV on again." / "I live alone." (`Sounds/Voice/
      tv_on_again.wav`, Windows' speech synthesis by `tools/make_voice.py`, a stand-in, its
      subtitle lines in its import settings). Game C++: `Cutscene` (plays its sequence on
      start or "play", turns `contexts_off` off and back on, the action "Skip" bound to
      `skip_key` in a context of its own, a "[Space] Skip" hint), `Subtitles` (the game's
      subtitle widget from `on_subtitle`), `Hands` hiding its crosshair while
      `camera.seen_through()`. No engine change
- [x] **Part 3b (item 44a): the rest of item 44 in the Apartment** (done 2026-12-25,
      Session 196). The intro played by a placed Sequence Player, "Intro Sequence" (Play
      on Start off): `Cutscene` sends it `play` and `skip` (`sequence_player`), its When
      Finished tells "Intro" `finished` and the controls come back (`sequence` from code
      kept for a Cutscene with no player). The sequence's move track (the TV camera pushing
      in), event keys (the TV Light's `turn_off` / `turn_on`, flickering out) and its own
      subtitle key ("[TV, whispering] ...No, you don't."). No engine change
- Later (part 1): a paused sequence's sounds paused with it (they play on now); sounds
  started from their middle when a sequence jumps or starts into them (Unreal's audio
  scrub); Restore State (what it moved put back as it ends); a model playing animation
  states taking a sequence's clip over them (Unreal: a slot); bars of their own from
  code without a camera
- Later: playback options per sequence like Unreal's (the player's input off, the player
  hidden, a play rate, a loop count), for when a second game needs them
- Later: sequence players cleaned up when the level changes, once game code can load
  levels (item 48); now they end when play stops
- Later (part 3): the Apartment's Skip key in Project Settings > Input with its other
  actions (now `Cutscene`'s `skip_key`, bound from code, as `project.ron` held the user's
  own changes); the contexts it turns off put back at the priority they had (all 0 in the
  Apartment; the engine can't say a context's priority yet: Unreal's `HasMappingContext`
  with `OutFoundPriority`); a recorded voice line instead of the speech synthesis (done
  in item 48 part 2c: a recorded, CC0 "Hello?" twice, the TV whispering "...Hello."); the
  intro not played again after a saved game is continued (item 48)
- [x] (item 47 part 1) `drive_active_sequence` no longer an exclusive system: an ordinary one
  that takes the world to itself (a command) only in a frame that poses, so the Timeline's
  preview doesn't stop every other system each frame while nothing plays or is scrubbed
  (a `run_if` alone wouldn't: Bevy 0.16 still waits for every running system before it
  looks at an exclusive system's condition)
