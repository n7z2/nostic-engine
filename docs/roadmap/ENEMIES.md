# Characters and enemies

Goal: something that hunts you believably.

## 1. Animated characters
- [x] Mixamo models play their clips
- [x] Idle, walk, run blended by speed (item 41: the Apartment's Stalker)
- [x] Animation states, like Unreal's Animation Blueprint state machine but set up as
      data and driven from game code: which clip plays in which state, blend times.
      The clips themselves are made in Blender
- [ ] One-off animations from code and events: attack, open door
- [ ] Footsteps at the moment the foot lands
- [ ] Face animation: shape keys made in Blender (blinks, expressions) imported and played
- [ ] Lip sync: mouth shapes keyed in Blender, or made from a voice line's sound
- [ ] Eyes and head that look at things
## 2. Finding the way
- [x] Navigation mesh made from the level, shown in the editor (item 41)
- [ ] Walk around obstacles (done, item 41; doors left out of the mesh, part 4b), open doors (roadmap item 43, the chase)
Rule 13: the engine gives characters ways to move, see and hear; how a monster
behaves is the game's own class (the Apartment's `Stalker`).

## 3. Senses (engine)
- [x] Line of sight, being looked at
- [ ] View cone, light and crouching make a difference
- [ ] Hearing (with [SOUND.md](SOUND.md) step 5): noises and a listener's range done (item 42
      part 1, `hearing.`), the Stalker woken and drawn by them; set per character with sight in item 43
## 4. Behaviour (game code, in the Apartment)
- [ ] Patrol between points placed in the editor
- [ ] Suspicious, search, chase, lose you
- [ ] Getting caught: death scene, back to checkpoint
## 5. Beyond
- [ ] Retargeting between skeletons, root motion
- [ ] Control rig: IK for hands, feet and looking at you

## Roadmap item 41 in parts (planned 2026-12-23)
Sections 1 (states and blends) and 2 (the navigation mesh, walking around obstacles) above,
core first (rule 15), four parts, each built, tested and checked by eye. What there was
before: models play their clips (one chosen in the level, faded into another by the editor
or the Timeline), clip events, and `nav.move_to` going straight at its goal. Left to other
items: one-off animations from code (montages), footsteps on a foot's moment, faces, lip
sync, looking at things (section 1's other lines); opening doors on the way (section 2);
senses and behaviour (items 42 and 43).
- [x] **Part 1: animation states and blends, from code** (Unreal: an Animation Blueprint's
      state machine and its variables, transitions with rules and blend times, a
      BlendSpace1D in a state, `SetAnimInstanceClass`, `GetCurrentStateName`). An
      **Animation States** file (`Name.states.ron`, in `assets/`) with a model's values
      (numbers and flags with their defaults), its states (each playing a clip, or a blend
      of clips by a value at points along it, synced as Unreal's blend spaces are, at a
      speed, looping or once) and the transitions between them (from a state or any, the
      value tests that must all hold, or the clip's end, a blend time; the first in the
      list wins). Played on a model (an object's own, or a model component) with its own
      graph, fading layers as Unreal's state machine does, the clip events of the leading
      clip told. Game code: `animation.set_states`, `states`, `state`, `time_in_state`,
      `set_number`, `number`, `set_flag`, `flag` in Rust and C++ (C API 67), the file
      chosen in code (a class's field) until part 2; put back on Stop. Tests, and a model
      with states seen in the game on a copy of the project (done 2026-12-23, Session 176:
      a state played backwards starts at its end; clips the model hasn't got said once)
- [x] **Part 2: Animation States in the editor** (Unreal: the Animation Blueprint editor's
      state machine graph, a blend space's samples, a skeletal mesh's Anim Class), in two:
  - [x] **2a: the Animation States tab**, opened from Assets (and made with Assets' + New):
        the values, the states with what they play, the transitions with their tests and
        blend times, as lists and fields in our look (no graph yet: a Later line), a
        preview of its Preview Model with the values as sliders and the state it's in;
        the file kind in Assets; a state's **Start Again On Entry** (from part 1's review:
        as Unreal's Always Reset on Entry; otherwise coming back to a state it's still
        fading out of goes on from where it was) (done 2026-12-23, Session 177)
  - [x] **2b: on models in the level.** Properties > Animation > Animation States on a
        model and a model component (saved with it; older levels read as before), the
        file kind in class fields' pickers (`AssetKind::AnimationStates`, C API 68), the
        files in Where It's Used and Delete's list, and a moved model's or states file's
        path corrected in them and in the levels (open ones follow already), the
        file read again when it changes while playing (`StatesPlay::take_over`, made in
        2a, keeps where it is), and (from part 1's review) clips other code or the editor
        asks for while states play refused with a warning until one-off animations
        (montages, another item) come (done 2026-12-23, Session 178: the field on both,
        played before the class begins; the kind in pickers, C API 68; states files'
        Preview Model and levels' Animation States in Where It's Used and moves; read
        again within a second; Properties' clip Play off while states play)
- [x] **Part 3: the navigation mesh and paths** (Unreal: Recast NavMesh, NavMeshBoundsVolume,
      `P` to show it, path following, `UNavigationSystemV1::FindPathToLocationSynchronously`,
      `ProjectPointToNavigation`, `GetRandomReachablePointInRadius`). A **Navigation Bounds**
      volume placed in the level; a navigation mesh built from what's solid inside it (by a
      well kept Rust Recast port, credited, or our own voxel builder if none fits Bevy 0.16),
      for a walker's radius, height, step and slope in Project Settings; built again in the
      background as the level changes in the editor, kept beside the level and read as it
      opens; shown in the viewport (Show > Navigation); `nav.move_to` and `move_to_object`
      following paths round obstacles (and Failed when there's no way), `nav.find_path`,
      `nav.project_point`, `nav.random_point` in Rust and C++ (C API 69); a level without
      bounds goes straight as now. In two:
  - [x] **3a: the mesh and paths, in play.** A **Navigation Bounds** box (Unreal's
        NavMeshBoundsVolume: Create > Helpers, its Size in Properties, drawn as lines as
        Bake Bounds is); the mesh built by `rerecast` (a maintained Rust port of Recast,
        MIT / Apache, credited; `oxidized_navigation` has no Bevy 0.16 release) from what
        blocks characters in it, for a walker's radius, height, step and slope
        (`project.ron`'s `navigation`, a character's defaults), in the background as play
        starts and again when another level opens; our own paths on it (A* over its
        polygons, then the funnel, as Detour); `nav.move_to` and `move_to_object` following
        them round obstacles (Failed when there's no way), `nav.find_path`,
        `nav.project_point`, `nav.random_point`, `nav.is_building` in Rust and C++ (C API
        69); a level without bounds goes straight as now (done 2026-12-23, Session 179:
        rerecast 1.0 for the mesh, our A* crossing sides where the way is shortest and
        Detour's funnel; `nav` on every C++ actor, not only characters; a move asked for
        while the mesh is built waits, and ends Blocked if there's no way then)
  - [x] **3b: in the editor**, in two:
    - [x] **3b-1:** Project Settings > Navigation (the walker's fields); the mesh built
          again in the background as the level changes while editing; shown in the
          viewport (Show > Navigation, `P`) (done 2026-12-24, Session 180: built from the
          solid meshes as character placement asks them, 0.3 s after the last change, the
          mesh before shown meanwhile, pawns left out as in play; play builds its own (from
          the review: no reuse of the editing mesh); bounds
          placed or removed while playing noticed; a filled mesh, an on/off preference and
          several walkers under EDITOR.md's Later)
    - [x] **3b-2:** the mesh kept beside the level and read as it opens (ready from the
          start of play, and in a game) (done 2026-12-24, Session 181: `Hall.navmesh`,
          written by the editor with the level's save (and again when a build of the
          objects as saved differs: a model read again, filters, a class's base), never for
          edits not saved, with the fingerprint of the level's objects and the walker; play
          in the editor and a game start with it when it's of the objects as play starts
          and the editor wasn't behind, as Unreal's Static, else build their own; Project
          Settings > Navigation > Play > Rebuild At Play always builds; copied and deleted
          with its level in Assets, and taken along by Standalone Game)
- [x] **Part 4: the Apartment.** The Stalker as an animated model (made by a tool script:
      idle, walk and run), its Animation States with a blend by speed, set from its C++ by
      how fast it goes; Navigation Bounds round the flat, the Stalker walking round its
      furniture to the player; tests, pictures, frame times (done 2026-12-24, Session 182:
      `tools/make_stalker.py` with Blender 5.3, `Stalker.states.ron` blending by `speed`,
      the engine's `movement.velocity()` for it (C API 70), "Navigation Bounds: Flat" and
      `Apartment.navmesh` written by the editor; frame times as before, within the noise)
- [x] **Part 4b: doors out of the mesh.** Affects Navigation on objects and components
      (on by default, saved only when off, Properties > Collision; Unreal's Can Ever
      Affect Navigation), left out of the editor's mesh and play's as characters are, and
      `nav.set_affects_navigation` / `affects_navigation` for game code (C API 71); the
      Apartment's doors and door prefabs unticked, so the woken Stalker follows the player
      out of the storage room through its door, round the breakfast bar (done 2026-12-24,
      Session 183). The Stalker opening doors itself is part of roadmap item 43's chase
- Later: Export Game (roadmap item 48) builds every level's navigation mesh again and
  takes the `.navmesh` files along, as Unreal's Build All before packaging (until then a
  level's file is as the editor last wrote it: open each level after changing models'
  collision, or turn on Rebuild At Play)
- Later (known gap): a collision filter change made in the same frame as pressing Play, or a reimport that finishes just after it, can give one Play session the mesh from before the change. The rebuild after Stop rewrites the file, so the next Play is right.
