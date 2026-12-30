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
- [x] **Part 2: the build**, in 3 parts (planned 2026-12-28):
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
  - [x] **2b: the final kind**, in 2 parts (split 2026-12-29):
    - [x] **2b1: Development / Final.** Game Build chosen in the Export dropdown (Unreal's
          Binary Configuration, radio buttons) and Project Settings > Export > Build; Final
          building the game's program with Cargo from the engine's source (optimised,
          without the `profiler` feature, its `final` feature: no game console, no console
          window) in a target folder of its own, and the game's C++ in Release into
          `build/Final/Binaries` (its library taking the editor's place in the export),
          what the builds say in the toast and the Console; the folders checked before
          the build. (Done 2026-12-29, Session 220.)
    - [x] **2b2: navigation meshes built again.** Every exported level's navigation mesh
          built again before an export (ENEMIES.md, "Later"), as Unreal's Build All
          before packaging. (Done 2026-12-29, Session 221: the levels with Navigation
          Bounds opened by the game program run hidden, `--build-navigation`; a mesh
          built only where it isn't up to date (the level's objects, the walker and a
          new fingerprint of what's solid, kept in the `.navmesh`), into the export
          only, never beside the level.)
  - [x] **2c: the voice line.** The intro's stand-in voice line (Windows speech
        synthesis, item 44) replaced by a recorded or CC0 one whose licence is checked
        and credited, and Export warning while a stand-in is left. (Done 2026-12-29,
        Session 222: two takes of qubodup's "Fearing Hello" (Freesound, CC0, read on its
        page), `Sounds/Voice/hello.wav` by `tools/make_voice.py`, 22050 Hz mono; the
        subtitles changed to match, "Hello?" twice, and the TV's whisper to "...Hello.";
        no stand-in is left, so no Export warning was made.)
- [x] **Part 3: the rest of handing it out**, in 5 parts (planned 2026-12-29):
  - [x] **3a: the crash report and the start-up message.** The Final program has no
        console window (part 2b1), so `Couldn't start the game` reached no player. Engine
        `crash` (Unreal: the crash handler around `GuardedMain`, `Saved/Crashes`,
        `FMessageDialog`): every panic noted and the log's last lines kept from the start;
        a crash (a panic out of the app, or an error after a thread of its own panicked)
        written into the player's folder for the game (`Crashes\crash_<date>_<time>.log`,
        the newest 10 kept) and said in a message box; the start-up error in one too; none
        in an unattended run; the console's `crash` command (not in Final) to try it.
        (Done 2026-12-29, Session 223.)
  - [x] **3b: the player's settings kept between runs**: volumes, mouse, keys rebound in
        CONTROLS (GAME_CODE 8), in the player's own file beside `user_settings.ron`, set
        from the Apartment's OPTIONS. In 2 parts (planned 2026-12-29):
    - [x] **3b1: volumes and the game's own values.** The player's `game_settings.ron`
          beside `user_settings.ron`: their volumes (every sound, each sound group) chosen,
          heard once applied, on top of the others in the mixer, and the game's own numbers,
          flags and texts by name (`settings.set_master_volume`, `set_sound_group_volume`,
          `set_number` / `number(name, default)`, `set_flag`, `set_text`; Unreal: a
          `UGameUserSettings` subclass's config properties, `SaveConfig`; Unity
          `PlayerPrefs`); the Apartment's OPTIONS with MOUSE SPEED / INVERT MOUSE,
          which its PlayerCharacter turns by, and a SOUND tab beside CONTROLS. (Done 2026-12-29,
          Session 224.)
    - [x] **3b2: keys rebound kept.** The keys a player chooses kept in the same file,
          by row (context, action and the value the keys give), played in place of the
          game's keys of that row on top of every binding, the project's and game
          code's, whenever made (`input.bind_player_key`, `unbind_player_key`,
          `reset_player_key`, `reset_player_keys`, C API 84; Unreal:
          `UEnhancedInputUserSettings::MapPlayerKey`, `UnMapPlayerKey`,
          `ResetAllPlayerKeysInRow`, `SaveSettings`); the Apartment's CONTROLS keeping
          them, with DEFAULT KEYS. A row whose context or action is gone stays in the
          file doing nothing (a class may bind it later). (Done 2026-12-29, Session 225.)
  - [x] **3c: the game's name and icon**: Project Settings' icon on the window and the
        exported program (its Windows icon and version details), the name in both. (Done
        2026-12-30, Session 226: Project Settings > Description's Version, Icon, Company and
        Copyright (Unreal: Description, Platforms > Windows > Game Icon); engine `game_icon`,
        the icon on the game program's window and taskbar; Export Game writing the icon and
        the Windows details into the exported program with Windows' own resource functions,
        so no resource compiler; the Apartment's `assets/icon.png`, made by
        `tools/make_icon.py`.)
  - [x] **3d: only the assets the exported levels use** (what they and their classes'
        fields name, and what those name, and the game's icon), as Unreal cooks only what the
        maps reference.
        Packing them into a few files is roadmap item 56's (cooking and packing), not
        this item's. (Done 2026-12-30, Session 227: engine `export::assets_used` follows
        what's named from the exported levels (with their navigation meshes and lightmaps),
        `project.ron`, every data asset (`data.get` / `data.all` find them at run time, as
        Unreal's Asset Manager cooks primary assets), the classes' defaults and Project
        Settings > Export > Always Export (Unreal: Additional Asset Directories to Cook), then
        what `.ron` files name in quotes (a folder: the files in it; never an object's name or
        a Scene folder) and what a glTF names from its folder, each file's `.import.ron` and
        the `CREDITS.md` above it; what's left out and why, and paths named but missing, in the
        export's `assets_left_out.txt` and the Console. The `.ron` quote reader moved from the
        editor's referencers into the engine (`asset_names`). The Apartment: 73 files left out
        (prefabs only for placing, pictures packed in models, unplaced test models), 66 MB of
        assets to 56 MB; its main menu and intro play from the export with nothing missing.)
  - [x] **3e: an ending and credits**, game code in `test_level/` built from widgets and
        level loading, the credits read from `assets/Sounds/CREDITS.md` and the other
        CREDITS files. (Done 2026-12-30, Session 228: engine `files.load_text` /
        `files.find` (C API 85; Unreal `FFileHelper::LoadFileToString`,
        `IFileManager::FindFilesRecursive`); the Apartment's Credits (every `CREDITS.md`
        of `assets/` read as they open, paged over black, Enter / Space next, Escape
        ends) and Ending (the bedroom's "Zone: ending": a fade to black, the game paused,
        its lines, the credits, then the main menu; lines, times, credits and next level
        its fields); CREDITS in the main menu.)
- Later (part 2c): a check of a game's assets before an export, warning about any marked
  as stand-ins (Unreal: Data Validation), once a game keeps stand-ins it means to replace
  (the Apartment has none now).
- Later (part 2b1): `--start-at` and `--level` still work in a Final game, a mild cheat
  (the user decides whether Final ignores them, as it ignores `--run-commands` and
  `--open-console`).
- Later (part 3b1): taking one of the game's values for the player away again (Unity
  `PlayerPrefs.DeleteKey`, `HasKey`), and the game's values reset with
  `reset_to_defaults` (Unreal: a subclass's own `SetToDefaults`); brightness for the
  player (a gamma setting), once a game needs it.
- Later (part 3b2): more than one key of the player's per row (Unreal's key slots,
  `EPlayerMappableKeySlot`), a warning when a key chosen is already another action's,
  a gamepad's keys kept apart from the keyboard's (Unreal's hardware device), and key
  profiles; once a game needs them.
- Later (part 3c): Unreal's other Description rows, an `.ico` chosen as it
  is, a splash picture (EDITOR.md, "Later"); the engine's own default icon for a game with
  none (Unreal gives its own; ours is Windows' plain one).
- Later (part 3d): class fields known to name objects or say plain words (as the editor's
  referencers know them) left unfollowed, so an object's name that's also a folder's doesn't take
  that folder's files in (over-including is harmless, nothing is left out by it); why each file went
  in, listed too (Unreal's Size Map, the cook's dependency list); a warning before the export for
  a path named that isn't there (the export says it after).
- Later (part 3e): credits that scroll (a widget's size once laid out, Unreal's
  `GetDesiredSize`, isn't given to game code yet); the ending clearing or marking the save,
  so CONTINUE after it doesn't go back to before the ending (the user's call); writing a text
  file (`files.save_text`, Unreal's `SaveStringToFile`) once a game needs one.
- Later (part 3a): a crash of the game's C++ library that isn't a C++ exception (a bad
  pointer: Windows' structured exceptions, Unreal's `__try` around `GuardedMain`) written
  down too; every run's whole log in a file (Unreal's `Saved/Logs/<Game>.log`); the
  editor's own crash report; a window of our own instead of Windows' message box (Unreal's
  Crash Reporter, with a button to open the folder); a report sent anywhere.

## 1. Around the game
- [x] Main menu, pause, quit (item 48 part 1)
- [ ] Settings: volumes (the groups exist), mouse, resolution, brightness (volumes and
      mouse kept for the player: item 48 part 3b1; keys rebound kept: 3b2)
- [x] Loading screen, ending, credits (also from `assets/Sounds/CREDITS.md`) (item 48
      parts 1 and 3e)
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
- [ ] Only the assets the game's levels use go in (item 48 part 3d), packed into a few files
      (item 56)
- [ ] Name, icon, crash log (the crash report and start-up message: item 48 part 3a)
- [ ] Tested on a computer without Rust
