//! The Apartment's own programs (roadmap item 49 part a2): its game and its editor,
//! the engine's with the Apartment's Rust code in them, open a project `--project`
//! names, and a level with one of its components (`Swing`) opens and plays in them
//! without the warning a program without it gives. Run hidden, as the screenshot runs
//! are; needs a graphics card, as the editor does.
#![cfg(windows)]

use std::{
    path::{Path, PathBuf},
    process::Command,
};

use bevy::prelude::Transform;
use nos_engine::{
    level::{Level, LevelObjectData, ObjectKind},
    project::PROJECT_FILE,
};

/// What a program without a level's game component says of it (`nos_engine::game_state`).
const NOT_HERE: &str = "game components this program doesn't have";

/// A folder of this test's own, empty (every package's tests share the one above it).
fn folder(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("apartment_programs").join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A small game in `dir/hall`: its settings and its start level, with a door that
/// swings open as play starts.
fn small_game(dir: &Path) -> PathBuf {
    let game = dir.join("hall");
    std::fs::create_dir_all(game.join("assets/levels")).unwrap();
    std::fs::write(game.join(PROJECT_FILE), "(levels: (start_level: \"levels/Hall.level.ron\"))").unwrap();
    let mut door = LevelObjectData::new("Door", Transform::from_xyz(2.0, 1.0, 0.0), ObjectKind::Empty);
    door.game_components.insert("Swing".into(), "(open: true, angle: 90.0, speed: 180.0, hinge: 0.5)".into());
    let mut level = Level::empty("Hall");
    level.objects.push(door);
    level.save(&game.join("assets/levels/Hall.level.ron")).unwrap();
    game
}

/// Runs `program` hidden from `dir` with `args`: whether it ended well, what it said.
fn run(program: &str, args: &[&str], dir: &Path) -> (bool, String) {
    let output = Command::new(program).current_dir(dir).arg("--unattended").args(args).output().unwrap();
    let said = [output.stdout, output.stderr].map(|bytes| String::from_utf8_lossy(&bytes).into_owned()).concat();
    (output.status.success(), said)
}

#[test]
fn the_apartments_game_plays_a_level_with_its_components() {
    let dir = folder("game");
    small_game(&dir);
    let args = ["--project", "hall", "--screenshot", "game.png", "--frames", "30"];
    let (ended_well, said) = run(env!("CARGO_BIN_EXE_apartment-test-game"), &args, &dir);
    assert!(ended_well && dir.join("game.png").exists(), "{said}");
    assert!(said.contains("Loaded ") && said.contains("Hall.level.ron"), "its start level opened:\n{said}");
    assert!(!said.contains(NOT_HERE), "the Swing is the game's own:\n{said}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_apartments_editor_opens_and_plays_a_level_with_its_components() {
    let dir = folder("editor");
    small_game(&dir);
    let args = ["--project", "hall", "--play", "--ui-screenshot", "editor.png", "--frames", "60"];
    let (ended_well, said) = run(env!("CARGO_BIN_EXE_apartment-test-editor"), &args, &dir);
    assert!(ended_well && dir.join("editor.png").exists(), "{said}");
    assert!(said.contains("Loaded ") && said.contains("Hall.level.ron"), "its start level opened:\n{said}");
    assert!(!said.contains(NOT_HERE), "the Swing is the game's own:\n{said}");
    let _ = std::fs::remove_dir_all(&dir);
}
