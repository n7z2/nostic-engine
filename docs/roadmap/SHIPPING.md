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
- [ ] **Part 2: the build.** Export > Export Game and an Export button on the top bar
      (Unreal: Platforms > Package Project): a folder with the game's program (its own,
      built with its Rust code, item 49 part a2: the editor's `GameProgram`), its
      `project.ron`, `assets/` and `Binaries/`, without the editor; a final kind built
      without the `profiler` feature; packaging settings (which levels, the start
      level: the main menu's) in Project Settings; the exported game run hidden to
      check it; the intro's stand-in voice line replaced by a recorded or CC0 one
      before the game is exported (Export warns while it's the stand-in).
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
- [ ] One command makes a folder with the game and its assets, without the editor
- [ ] **Export > Export Game** (Unreal's Platforms > Package Project, rule 15's
      name) on the right of the editor's top bar, after Select (left out of
      roadmap item 21 part 3 until it exists); packaging settings (which levels,
      the start level) in Project Settings
- [ ] Only the assets the game's levels use go in, packed into a few files
- [ ] Name, icon, crash log
- [ ] Tested on a computer without Rust
