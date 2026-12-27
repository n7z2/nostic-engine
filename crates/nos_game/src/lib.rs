//! A project's game on its own, without the editor, straight into Play mode: a
//! window named after the game, drawn at the window's size times the render
//! scale, on the project's start level (`project.ron`, Project Settings > Levels
//! in the editor), with the classes of its C++ library (`Binaries/`) and the
//! game's own Rust code, if it has any.
//!
//! The engine's own game program (`main.rs`) runs [`run`] with no game code, and
//! plays any project's levels and C++:
//!
//!     cargo run --bin nos_game -- --project my_game [--level my_game/assets/levels/Other.level.ron]
//!
//! A game with Rust code builds a game program of its own, as a Bevy game is built:
//! its package's `src/main.rs` adds its plugin to the engine's game app.
//!
//! ```ignore
//! fn main() -> std::process::ExitCode { nos_game::run(my_game::MyGamePlugin) }
//! ```
//!
//! Without `--project`, the project is the folder the exe is in: a finished game
//! is this exe, under any name, beside its `project.ron`, `assets/` and
//! `Binaries/`. Unreal: `UnrealEditor.exe Game.uproject -game`, a game target,
//! and a packaged game's exe.
//!
//! The window follows the player's settings (`project.ron`'s `screen` section,
//! with the player's own file over it). `--window 1280x720` opens a window that
//! size in pixels; `--user-settings file.ron` uses another player's file;
//! `--screenshot out.png [--frames N]` saves the window at frame N and quits.
//! `--start-at x,y,z,turn` has the player start there (metres and degrees), and
//! `--engine-version` only says which engine it's made from: both are the editor's
//! (Play > In Its Own Program, `nos_engine::standalone`).

use std::process::ExitCode;

use bevy::{app::Plugins, prelude::*};
use nos_engine::{
    actor::cpp::ProjectCppPlugin,
    prelude::*,
    project::{open_project, open_project_in_args, project_dir, ProjectSettings, PROJECT_FLAG},
    standalone::{engine_version, VERSION_FLAG},
};

/// Plays the project the command line names (else the one beside the exe) with
/// `game`: the game's own plugins, its components, resources and systems (`()` for
/// none), added to the engine's game app beside the project's C++. A project that
/// can't be opened is said, and nothing opens. Gives the program's exit code.
/// Unreal: a game target's `IMPLEMENT_PRIMARY_GAME_MODULE`; Bevy: `App::new()
/// .add_plugins((DefaultPlugins, MyGamePlugin)).run()`.
pub fn run<M>(game: impl Plugins<M>) -> ExitCode {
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
            // The game's C++, until its classes are all in Rust (roadmap item 49).
            ProjectCppPlugin,
        ))
        .add_plugins(game)
        .add_systems(Startup, setup)
        .run();
    match ended {
        AppExit::Success => ExitCode::SUCCESS,
        AppExit::Error(code) => ExitCode::from(code.get()),
    }
}

/// The project the command line names, else the one the exe is in.
fn open_game() -> Result<(), String> {
    let args: Vec<String> = std::env::args().collect();
    if !open_project_in_args(&args)? {
        open_project(&project_dir()).map_err(|why| format!("{why}. {PROJECT_FLAG} <the game's folder> starts another"))?;
    }
    Ok(())
}

fn setup(mut commands: Commands, target: Res<NosRenderTarget>, env: Res<NosEnvironment>) {
    commands.spawn((Name::new("Game Camera"), nos_camera(&target, &env), PlayerCamera));
}
