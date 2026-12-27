//! The engine's own editor: `cargo run --bin editor -- --project my_game` opens
//! the game in `my_game` (its `project.ron`, `assets/`, C++ and `Binaries/`),
//! playing in its own program in the engine's (`nos_game`); without `--project`,
//! no game. A game with Rust code builds an editor of its own with it: [`editor::run`].

fn main() -> std::process::ExitCode {
    editor::run((), nos_engine::standalone::ENGINE_GAME_PROGRAM)
}
