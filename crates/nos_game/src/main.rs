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

use std::process::ExitCode;

use bevy::prelude::*;
use nos_engine::{
    actor::cpp::ProjectCppPlugin,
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
    // Project Settings > Description: the window's title.
    let project = ProjectSettings::load(&ProjectSettings::file());
    let ended = App::new()
        .add_plugins(default_plugins(&project.name()))
        .insert_resource(project)
        .add_plugins((
            NosEnginePlugin {
                start_mode: EngineMode::Playing,
            },
            NosPresentPlugin,
            DemoPlugin,
            ProjectCppPlugin,
        ))
        .add_systems(Startup, setup)
        .run();
    match ended {
        AppExit::Success => ExitCode::SUCCESS,
        AppExit::Error(code) => ExitCode::from(code.get()),
    }
}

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
