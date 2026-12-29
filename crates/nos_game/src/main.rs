//! A project's game on its own, without the editor, straight into Play mode: a
//! window named after the game, drawn at the window's size times the render
//! scale, on the project's start level (`project.ron`, Project Settings > Levels
//! in the editor), with the classes of its C++ library (`Binaries/`).
//!
//!     cargo run --bin nos_game -- --project my_game [--level my_game/assets/levels/Other.level.ron]
//!
//! Without `--project`, the project is the folder the exe is in: a finished game
//! is this exe, under any name, beside its `project.ron`, `assets/` and
//! `Binaries/`. Unreal: `UnrealEditor.exe Game.uproject -game`, and a packaged
//! game's exe.
//!
//! The window follows the player's settings (`project.ron`'s `screen` section,
//! with the player's own file over it). `--window 1280x720` opens a window that
//! size in pixels; `--user-settings file.ron` uses another player's file;
//! `--screenshot out.png [--frames N]` saves the window at frame N and quits.
//! `--start-at x,y,z,turn` has the player start there (metres and degrees), and
//! `--engine-version` only says which engine it's made from: both are the editor's
//! (Play > In Its Own Program, `nos_engine::standalone`).
//! `--build-navigation <folder> <level>...` plays nothing: it opens each level as the
//! editor does and builds its navigation mesh again into the folder where it isn't
//! up to date, then quits (Export Game runs it, `nos_engine::nav::build_levels`;
//! Unreal: a commandlet); not with the `final` feature.
//!
//! Built with the `final` feature (Export Game's Final kind: `cargo build --release
//! -p nos_game --features final`), it's the game as it's handed out: the game's
//! console can't be opened, and on Windows no console window opens beside the
//! game's (what it says still goes to whoever started it with its output taken).
//! Unreal: a Shipping build.

// No console window for a game handed out.
#![cfg_attr(all(feature = "final", windows), windows_subsystem = "windows")]

use std::process::ExitCode;

use bevy::prelude::*;
use nos_engine::{
    actor::cpp::ProjectCppPlugin,
    asset_root,
    console::GameConsole,
    nav::build_levels::LevelsNavigationBuild,
    prelude::*,
    project::{open_project, open_project_in_args, project_dir, ProjectSettings, PROJECT_FILE, PROJECT_FLAG},
    standalone::{engine_version, VERSION_FLAG},
};

fn main() -> ExitCode {
    if std::env::args().any(|arg| arg == VERSION_FLAG) {
        println!("{}", engine_version());
        return ExitCode::SUCCESS;
    }
    if let Err(why) = open_game() {
        eprintln!("Couldn't start the game: {why}");
        return ExitCode::FAILURE;
    }
    // The levels' navigation built again: nothing plays, the levels are opened as
    // the editor opens them.
    let args: Vec<String> = std::env::args().collect();
    let navigation = match LevelsNavigationBuild::in_args(&args, asset_root()) {
        // Not a game handed out's to do (Unreal's Shipping has no commandlets).
        Some(_) if cfg!(feature = "final") => {
            eprintln!("A game handed out doesn't build navigation meshes: the engine's own game program does");
            return ExitCode::FAILURE;
        }
        Some(Err(why)) => {
            eprintln!("{why}");
            return ExitCode::FAILURE;
        }
        Some(Ok(build)) => Some(build),
        None => None,
    };
    let start_mode = if navigation.is_some() { EngineMode::Editing } else { EngineMode::Playing };
    // Project Settings > Description: the window's title.
    let project = ProjectSettings::load(&ProjectSettings::file());
    let mut app = App::new();
    app.add_plugins(default_plugins(&project.name()))
        .insert_resource(project)
        .add_plugins((
            NosEnginePlugin { start_mode },
            NosPresentPlugin,
            DemoPlugin,
            ProjectCppPlugin,
        ))
        .add_systems(Startup, setup);
    app.world_mut().resource_mut::<GameConsole>().set_enabled(HAS_CONSOLE);
    if let Some(build) = navigation {
        app.insert_resource(build);
    }
    let ended = app.run();
    match ended {
        AppExit::Success => ExitCode::SUCCESS,
        AppExit::Error(code) => ExitCode::from(code.get()),
    }
}

/// The game's console can be opened: not in a game handed out (the `final` feature).
const HAS_CONSOLE: bool = !cfg!(feature = "final");

/// The project the command line names, else the one the exe is in (an exported
/// game's, Export > Export Game: whatever folder a shell started it from, or what
/// its `CARGO_MANIFEST_DIR` says), else the engine's own guess ([`project_dir`]).
fn open_game() -> Result<(), String> {
    let args: Vec<String> = std::env::args().collect();
    if !open_project_in_args(&args)? {
        let beside = std::env::current_exe().ok().and_then(|exe| exe.parent().map(std::path::Path::to_path_buf));
        let folder = beside.filter(|dir| dir.join(PROJECT_FILE).is_file()).unwrap_or_else(project_dir);
        open_project(&folder).map_err(|why| format!("{why}. {PROJECT_FLAG} <the game's folder> starts another"))?;
    }
    Ok(())
}

fn setup(mut commands: Commands, target: Res<NosRenderTarget>, env: Res<NosEnvironment>) {
    commands.spawn((Name::new("Game Camera"), nos_camera(&target, &env), PlayerCamera));
}
