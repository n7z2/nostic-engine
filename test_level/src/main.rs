//! The Apartment's game: the engine's game program with the Apartment's Rust code in
//! it, as a Bevy game is built. `cargo run --bin apartment -- --project test_level`
//! (a finished game: this exe beside its `project.ron`, without `--project`).

fn main() -> std::process::ExitCode {
    nos_game::run(apartment::ApartmentPlugin)
}
