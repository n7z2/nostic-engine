//! The engine's own game program: any project's game on its own, with its C++ and no
//! Rust code of its own (a game with Rust code builds its own: [`nos_game::run`]).
//!
//!     cargo run --bin nos_game -- --project my_game

fn main() -> std::process::ExitCode {
    nos_game::run(())
}
