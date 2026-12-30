//! Export > Export Game on the Apartment (`nos_engine::export`): the folder it
//! makes holds what a player needs and nothing of the project being worked on, and
//! the game in it starts on its own, as a player starts it: its program run from
//! another folder, without `--project`, hidden. The levels' navigation meshes are
//! looked at first and built again where they aren't up to date, into the export.
//! It's made from a copy of the Apartment with its icon chosen, so the game's icon
//! and Windows details are checked in its program and on its window. Only the assets
//! the game uses go in, what its classes name by default among them, and those left
//! out are listed in the export; the game in it plays its main menu and the
//! Apartment's intro with none of its files missing.

use std::path::{Path, PathBuf};

use nos_engine::export::{class_defaults, export_game, BuildKind, EngineSource, ExportEvent, ExportGame, LEFT_OUT_FILE};

/// The engine's game program, built beside the editor (`cargo build` builds it).
fn the_game_program() -> PathBuf {
    let program = Path::new(env!("CARGO_BIN_EXE_apartment-test-editor")).with_file_name(format!("nos_game{}", std::env::consts::EXE_SUFFIX));
    assert!(program.exists(), "{} isn't built: `cargo build` builds it", program.display());
    program
}

/// Copies the folder `from` into `to`, all but what `skip` says.
fn copy_folder(from: &Path, to: &Path, skip: &dyn Fn(&Path) -> bool) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let path = entry.unwrap().path();
        if skip(&path) {
            continue;
        }
        let place = to.join(path.file_name().unwrap());
        if path.is_dir() {
            copy_folder(&path, &place, skip);
        } else {
            std::fs::copy(&path, &place).unwrap();
        }
    }
}

/// A copy of the Apartment's folder with its icon chosen (Project Settings >
/// Description > Icon, saved as the editor saves it), so its own `project.ron` stays
/// as it is: its C++ build folder left out but for a file, to see it isn't exported.
fn the_apartment_with_its_icon(apartment: &Path) -> PathBuf {
    let copy = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("apartment-export-project").join("Apartment");
    let _ = std::fs::remove_dir_all(copy.parent().unwrap());
    copy_folder(apartment, &copy, &|path| path == apartment.join("build") || path.ends_with("target"));
    std::fs::create_dir_all(copy.join("build")).unwrap();
    std::fs::write(copy.join("build/Apartment.sln"), "the C++ build's").unwrap();
    let file = copy.join("project.ron");
    let mut settings = nos_engine::project::ProjectSettings::load(&file);
    settings.description.icon = "icon.png".into();
    settings.description.version = "0.9.1".into();
    settings.save(&file).unwrap();
    copy
}

/// Every file under `folder`, as paths in it with `/`s, hidden ones too.
fn files_in(folder: &Path) -> Vec<String> {
    let mut found = Vec::new();
    let mut folders = vec![(folder.to_path_buf(), String::new())];
    while let Some((dir, at)) = folders.pop() {
        for entry in std::fs::read_dir(&dir).unwrap().flatten() {
            let place = format!("{at}{}", entry.file_name().to_string_lossy());
            if entry.path().is_dir() {
                folders.push((entry.path(), format!("{place}/")));
            } else {
                found.push(place);
            }
        }
    }
    found.sort();
    found
}

/// What the game's classes (its C++, loaded as the editor loads it) hold by default.
fn the_apartments_class_defaults() -> Vec<String> {
    let app = apartment_tests::test_app_with(30.0, apartment_tests::GamePlugin);
    let world = app.world();
    assert!(world.resource::<nos_engine::actor::ActorRegistry>().0.contains_key("Door"), "the Apartment's classes are loaded");
    class_defaults(world.get_resource(), world.get_resource())
}

/// Runs the exported game's `program` as a player starts it: from `from`, with no
/// project named, nor the folder cargo runs tests from, hidden; with `args`. What it
/// said; it ended well.
fn play(program: &Path, from: &Path, name: &str, args: &[&str]) -> String {
    let log = from.join(format!("{name}.log"));
    let output = std::fs::File::create(&log).unwrap();
    let status = std::process::Command::new(program)
        .current_dir(from)
        .env_remove("CARGO_MANIFEST_DIR")
        .env_remove("BEVY_ASSET_ROOT")
        .stdout(output.try_clone().unwrap())
        .stderr(output)
        .args(args)
        .status()
        .unwrap();
    let said = std::fs::read_to_string(&log).unwrap_or_default();
    assert!(status.success(), "the exported game ended with {status}:\n{said}");
    said
}

/// Lines of what the game said that tell of a file it didn't find or couldn't read.
fn missing_files(said: &str) -> Vec<&str> {
    let words = ["Path not found", "Failed to load", "Load failed", "couldn't be read", "cannot find", "No sounds in", "isn't in the game's assets", "not found"];
    said.lines().filter(|line| words.iter().any(|w| line.contains(w))).collect()
}

/// How many icons Windows finds in `program`, as Explorer finds them.
#[cfg(windows)]
fn icons_in(program: &Path) -> u32 {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "shell32")]
    extern "system" {
        fn ExtractIconExW(file: *const u16, index: i32, large: *mut isize, small: *mut isize, icons: u32) -> u32;
    }
    let file: Vec<u16> = program.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: `file` ends with 0; index -1 only counts, writing into no buffers.
    unsafe { ExtractIconExW(file.as_ptr(), -1, std::ptr::null_mut(), std::ptr::null_mut(), 0) }
}

#[test]
fn the_exported_apartment_has_what_a_player_needs_and_starts_on_its_own() {
    let game = the_apartment_with_its_icon(&apartment_tests::open_the_apartment());
    let into = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("apartment-export");
    let _ = std::fs::remove_dir_all(&into);
    let mut copied = 0;
    let mut said = Vec::new();
    let navmesh = game.join("assets/levels/Apartment.navmesh");
    let kept = std::fs::read(&navmesh).expect("the Apartment's navigation mesh, written by the editor");
    // Development whatever the project chose: the Final kind's real build takes minutes.
    let class_defaults = the_apartments_class_defaults();
    let export = ExportGame { project: game.clone(), program: the_game_program(), into: into.clone(), build: BuildKind::Development, engine: EngineSource::this_engine(), class_defaults };
    let report = export_game(&export, &mut |event| match event {
        ExportEvent::Copied { files, .. } => copied = files,
        other => said.push(other),
    })
    .unwrap_or_else(|why| panic!("{why}"));
    assert_eq!(copied, report.files, "each file said as it's copied");

    // The navigation of the levels with Navigation Bounds (the Apartment's only) looked
    // at first, by the game program, and built again only if it isn't up to date,
    // never beside the level.
    assert_eq!(said.first(), Some(&ExportEvent::Building("the levels' navigation meshes".into())), "{said:?}");
    let verdict = said.iter().find_map(|event| match event {
        ExportEvent::BuildSaid(line) if line.starts_with("levels/") => Some(line.clone()),
        _ => None,
    });
    let verdict = verdict.unwrap_or_else(|| panic!("what became of the Apartment's mesh: {said:?}"));
    assert!(verdict.starts_with("levels/Apartment.level.ron: its navigation mesh"), "{verdict}");
    assert_eq!(std::fs::read(&navmesh).unwrap(), kept, "the game's own file as it was");
    let exported = std::fs::read(report.folder.join("assets/levels/Apartment.navmesh")).unwrap();
    if verdict.contains("built again:") {
        assert_ne!(exported, kept, "the one built again: {verdict}");
    } else {
        assert_eq!(exported, kept, "the one kept: {verdict}");
    }

    // The game's own name, its program renamed; its settings, assets and library.
    let folder = report.folder.clone();
    assert_eq!(folder.file_name().unwrap(), "Apartment");
    assert_eq!(report.program, folder.join(format!("Apartment{}", std::env::consts::EXE_SUFFIX)));
    assert!(report.program.is_file() && folder.join("project.ron").is_file());
    assert!(folder.join("assets/levels/Apartment.level.ron").is_file() && folder.join("assets/levels/MainMenu.level.ron").is_file());
    assert!(folder.join("assets/Sounds/CREDITS.md").is_file(), "the credits go with the sounds");
    assert!(folder.join("Binaries/Apartment.dll").is_file());
    assert!(folder.join(nos_engine::export::EXPORT_MARKER).is_file(), "marked as an export, so the next replaces it");
    // Its Windows details: the game's name, as its program's file description and
    // original file name, and its version; its icon in the program, and in its
    // assets for the window.
    let program = std::fs::read(&report.program).unwrap();
    let wide = |text: &str| text.encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<u8>>();
    let has = |text: &str| program.windows(wide(text).len()).any(|w| w == wide(text).as_slice());
    assert!(has("VS_VERSION_INFO") && has("Apartment.exe") && has("0.9.1"), "the program's details are the game's");
    #[cfg(windows)]
    assert_eq!(icons_in(&report.program), 1, "the Apartment's icon in its program");
    assert!(folder.join("assets/icon.png").is_file(), "the window's icon");
    // Nothing of the project being worked on: no sources, build files, debugger's
    // file or the editor's own.
    for left_out in ["src", "build", "tests", "tools", "CMakeLists.txt", ".editor", "Binaries/Apartment.pdb", "assets/videos/.gitkeep"] {
        assert!(!folder.join(left_out).exists(), "{left_out} isn't in the exported game");
    }
    assert!(report.levels.iter().any(|level| level == "levels/MainMenu.level.ron"), "every level: none are listed");

    // Only what the game uses: each file of its assets either in the export or listed
    // as left out with why, none named that isn't there.
    let (all, exported) = (files_in(&game.join("assets")), files_in(&folder.join("assets")));
    let left_out: Vec<&str> = report.left_out.iter().map(|one| one.place.as_str()).collect();
    for place in &all {
        let hidden = place.split('/').any(|part| part.starts_with('.'));
        let (is_in, is_left) = (exported.contains(place), left_out.contains(&place.as_str()));
        assert!(hidden && !is_in && !is_left || !hidden && is_in != is_left, "{place}: exported {is_in}, left out {is_left}");
    }
    assert!(exported.iter().all(|place| all.contains(place)), "nothing but the game's own");
    assert!(report.not_found.is_empty(), "the Apartment names nothing it hasn't: {:?}", report.not_found);
    for used in [
        "Cutscenes/Intro.sequence.ron",                    // the intro's, a class's field names it
        "Sounds/Voice/hello.wav",                          // the sequence names it
        "Sounds/Voice/hello.wav.import.ron",               // with its import settings
        "Sounds/Doors/Open/door_open_1.wav",               // a folder of sounds the Door names
        "Items/Bedroom Key.data.ron",                      // a data asset
        "Items/bedroom_key.glb",                           // what it names
        "Textures/Shared/wood_dark.png",                   // a level object's texture
        "Materials/Neon.material.ron",                     // a parent of a material
        "Sounds/CREDITS.md",                               // the credits of what's used
        "icon.png",                                        // the project's settings name it
    ] {
        assert!(exported.iter().any(|place| place == used), "{used} goes in: {:?}", report.left_out);
    }
    let list = std::fs::read_to_string(folder.join(LEFT_OUT_FILE)).unwrap();
    for one in &report.left_out {
        assert!(list.contains(&format!("  {}: {}\n", one.place, one.why)), "{} in the list:\n{list}", one.place);
    }

    // Started as a player starts it: from another folder, with no project named,
    // nor the folder cargo runs tests from.
    let picture = into.join("game.png");
    let said = play(&report.program, &into, "game", &["--unattended", "--screenshot", &picture.to_string_lossy(), "--frames", "120"]);
    let library = folder.join("Binaries").join("Apartment.dll");
    assert!(said.contains("Loaded the game's C++ from") && said.contains(&library.display().to_string()), "its own library:\n{said}");
    let start = nos_engine::project::ProjectSettings::load(&game.join("project.ron")).levels.start_level;
    assert!(picture.is_file() && said.contains(&start), "it drew its start level, {start}:\n{said}");
    assert!(said.contains("The window's icon is icon.png"), "its window has the game's icon:\n{said}");
    assert_eq!(missing_files(&said), Vec::<&str>::new(), "none of its files missing");
    // The Apartment played past its intro's end (9 s): none of what it uses missing.
    let (picture, level) = (into.join("apartment.png"), folder.join("assets/levels/Apartment.level.ron"));
    let args = ["--unattended", "--level", &level.to_string_lossy(), "--screenshot", &picture.to_string_lossy(), "--frames", "900"];
    let said = play(&report.program, &into, "apartment", &args);
    assert!(said.contains(&format!("Loaded {}", level.display())) && picture.is_file(), "it played the exported Apartment:\n{said}");
    assert_eq!(missing_files(&said), Vec::<&str>::new(), "none of its files missing:\n{said}");
    let _ = std::fs::remove_dir_all(&into);
    let _ = std::fs::remove_dir_all(game.parent().unwrap());
}

/// The Apartment's icon (`assets/icon.png`, made by `tools/make_icon.py`), which
/// Project Settings > Description > Icon can choose: a picture the engine takes as a
/// game's icon, as large as Windows shows one.
#[test]
fn the_apartments_icon_is_a_game_icon() {
    let assets = apartment_tests::asset_root();
    let icon = nos_engine::game_icon::GameIcon::read(&assets.join("icon.png")).unwrap_or_else(|why| panic!("{why}"));
    assert_eq!(icon.picture.dimensions(), (256, 256));
    assert_eq!(icon.at_size(16).dimensions(), (16, 16));
}
