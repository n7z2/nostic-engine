//! Export > Export Game on the Apartment (`nos_engine::export`): the folder it
//! makes holds what a player needs and nothing of the project being worked on, and
//! the game in it starts on its own, as a player starts it: its program run from
//! another folder, without `--project`, hidden. The levels' navigation meshes are
//! looked at first and built again where they aren't up to date, into the export.

use std::path::{Path, PathBuf};

use nos_engine::export::{export_game, BuildKind, EngineSource, ExportEvent, ExportGame};

/// The engine's game program, built beside the editor (`cargo build` builds it).
fn the_game_program() -> PathBuf {
    let program = Path::new(env!("CARGO_BIN_EXE_apartment-test-editor")).with_file_name(format!("nos_game{}", std::env::consts::EXE_SUFFIX));
    assert!(program.exists(), "{} isn't built: `cargo build` builds it", program.display());
    program
}

#[test]
fn the_exported_apartment_has_what_a_player_needs_and_starts_on_its_own() {
    let game = apartment_tests::open_the_apartment();
    let into = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("apartment-export");
    let _ = std::fs::remove_dir_all(&into);
    let mut copied = 0;
    let mut said = Vec::new();
    let navmesh = game.join("assets/levels/Apartment.navmesh");
    let kept = std::fs::read(&navmesh).expect("the Apartment's navigation mesh, written by the editor");
    // Development whatever the project chose: the Final kind's real build takes minutes.
    let export = ExportGame { project: game.clone(), program: the_game_program(), into: into.clone(), build: BuildKind::Development, engine: EngineSource::this_engine() };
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
    // Nothing of the project being worked on: no sources, build files, debugger's
    // file or the editor's own.
    for left_out in ["src", "build", "tests", "tools", "CMakeLists.txt", ".editor", "Binaries/Apartment.pdb", "assets/videos/.gitkeep"] {
        assert!(!folder.join(left_out).exists(), "{left_out} isn't in the exported game");
    }
    assert!(report.levels.iter().any(|level| level == "levels/MainMenu.level.ron"), "every level: none are listed");

    // Started as a player starts it: from another folder, with no project named,
    // nor the folder cargo runs tests from.
    let (picture, log) = (into.join("game.png"), into.join("game.log"));
    let output = std::fs::File::create(&log).unwrap();
    let status = std::process::Command::new(&report.program)
        .current_dir(&into)
        .env_remove("CARGO_MANIFEST_DIR")
        .env_remove("BEVY_ASSET_ROOT")
        .stdout(output.try_clone().unwrap())
        .stderr(output)
        .args(["--screenshot", &picture.to_string_lossy(), "--frames", "120"])
        .status()
        .unwrap();
    let said = std::fs::read_to_string(&log).unwrap_or_default();
    assert!(status.success(), "the exported game ended with {status}:\n{said}");
    let library = folder.join("Binaries").join("Apartment.dll");
    assert!(said.contains("Loaded the game's C++ from") && said.contains(&library.display().to_string()), "its own library:\n{said}");
    assert!(picture.is_file(), "it drew its start level:\n{said}");
    let _ = std::fs::remove_dir_all(&into);
}
