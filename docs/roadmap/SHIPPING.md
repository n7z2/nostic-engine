# A finished game

Goal: the 10 minute game in [FEATURE_COMPLETE.md](../FEATURE_COMPLETE.md), on a
friend's computer.

Rule 13: the engine gives pause, level loading, saving values, settings storage and
the build; the menus, what is saved and when are written in the game.

### Roadmap item 48 in parts (planned 2026-12-27, in 3 big parts)
- [x] **Part 1: level loading and saving values, then the Apartment's menus.** Engine:
      play begins once a level's files are read (models, material files with their
      parents, textures; Unreal: `BeginPlay` after the map loads), `world.load_level`
      (Unreal `OpenLevel`; in the editor's Play, Stop goes back to the level that was
      open), `level`, `start_level`, `name_of`, `quit`, `keep_across_levels` (Unity
      `DontDestroyOnLoad`), `is_loading_level`, `level_loading_progress`, the game's
      numbers and texts saved with its flags and counts, a Level field (C API 82).
      Apartment: GlowSwitch without its polling; a main menu level (START, CONTINUE,
      OPTIONS, QUIT), a pause menu, a loading screen kept across levels, the screen
      options opened from both, a save holding the level, the player's place, what
      they carry and the intro seen.
- [ ] **Part 2: the build**, in 3 parts (planned 2026-12-28):
  - [x] **2a: Export Game.** The top bar's Export dropdown after Select (Unreal:
        Platforms) with Export Game... (Package Project: a folder chosen in Windows'
        window, the last one offered again; a toast with its progress and where it
        went) and Export Settings... (Packaging Settings...); Project Settings > Export
        > Levels to Export (Unreal's List of maps to include in a packaged build:
        none listed, every level; the start level always in). Engine `export`: a folder
        named after the game with the game's program renamed, `project.ron`, `assets/`
        without the levels left out (and their meshes and lightmaps) and hidden files,
        `Binaries/` without `.pdb` / `.lib` / `.exp` / `.ilk`; the program asked which
        engine it's of first; made beside, the earlier export moved aside and deleted
        last; only a folder marked as an export (or empty) is ever cleared or replaced. The game's program opens the project beside it
        first. The exported Apartment run hidden to check it (a test, and by eye).
        (Done 2026-12-28, Session 219.)
  - [ ] **2b: the final kind.** Development / Final chosen in Export (Unreal's Binary
        Configuration, radio buttons), Final building the game's program optimised
        without the `profiler` feature and the game's C++ in Release, the game's console
        off in it (EDITOR.md, 11); every level's navigation mesh built again before an
        export (ENEMIES.md, "Later").
  - [ ] **2c: the voice line.** The intro's stand-in voice line (Windows speech
        synthesis, item 44) replaced by a recorded or CC0 one whose licence is checked
        and credited, and Export warning while a stand-in is left.
- [ ] **Part 3: the rest of handing it out.** The player's settings kept between
      runs (volumes, mouse, keys rebound in CONTROLS; GAME_CODE 8), only the assets the
      levels use packed into a few files, the game's name and icon, a crash log, an
      ending and credits (also from `assets/Sounds/CREDITS.md`).

## 1. Around the game
- [x] Main menu, pause, quit (item 48 part 1)
- [ ] Settings: volumes (the groups exist), mouse, resolution, brightness
- [ ] Loading screen, ending, credits (also from `assets/Sounds/CREDITS.md`)
## 2. Saving
- [ ] Checkpoints and save points
- [ ] What's saved: level, position, doors, inventory, flags
## 3. Handing it out
- [x] One command makes a folder with the game and its assets, without the editor
      (Export Game, item 48 part 2a)
- [x] **Export > Export Game** (Unreal's Platforms > Package Project, rule 15's
      name) on the right of the editor's top bar, after Select (left out of
      roadmap item 21 part 3 until it exists); packaging settings (which levels,
      the start level) in Project Settings (item 48 part 2a)
- [ ] Only the assets the game's levels use go in, packed into a few files
- [ ] Name, icon, crash log
- [ ] Tested on a computer without Rust
