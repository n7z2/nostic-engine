//! The Apartment's editor: the engine's editor with the Apartment's Rust code in it,
//! playing In Its Own Program in the Apartment's game (`apartment`, built beside it).
//! `cargo run --bin apartment_editor -- --project test_level`, as `run.cmd` does.

fn main() -> std::process::ExitCode {
    editor::run(apartment::ApartmentPlugin, "apartment")
}
