//! Export Game's Final kind ([`super::BuildKind::Final`]): the game's program and its C++
//! built for handing out before they're copied. The program is the engine's game
//! program (`nos_game`) built optimised, without what only measuring needs (the
//! `profiler` feature) and with its `final` feature (no game console, no console
//! window), by Cargo from the engine's own source; the game's C++ is built in
//! Release into a folder of its own ([`nos_build_tool::GameBuild::final_of_project`]),
//! so the editor's library is never replaced. Unreal: the Automation Tool's
//! BuildCookRun building the game's Shipping target before it stages.
//!
//! Both are built as the editor's Build C++ builds ([`nos_build_tool::BuildJob`]):
//! programs run with no window of their own, each line they say passed on, every
//! program they start stopped with them.

use std::path::{Path, PathBuf};

use nos_build_tool::{BuildStep, GameBuild};

use super::{EngineSource, ExportEvent};

/// The engine's game program's package in the engine's source, which the Final
/// kind builds.
pub const GAME_PROGRAM_PACKAGE: &str = "nos_game";

/// The folder in the engine's Cargo target folder the Final kind builds in: one of
/// its own, so it never waits for (or holds up) the engine's own builds, and what
/// they've built isn't built again in another way.
pub const FINAL_TARGET_FOLDER: &str = "final";

/// How many of the last lines a build said are kept, to say with why it failed.
const LINES_KEPT: usize = 40;

/// The engine's source folder: the one this engine was built from (its workspace's
/// `Cargo.toml`), which the Final kind builds the game's program from.
pub fn engine_source_dir() -> PathBuf {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..");
    std::fs::canonicalize(&dir).map(super::without_verbatim).unwrap_or(dir)
}

/// The Cargo to build with: the one that started this program (`CARGO`), else the
/// PATH's, else rustup's (`CARGO_HOME`, else `.cargo` in the user's folder); none if
/// none is there.
pub fn find_cargo() -> Option<PathBuf> {
    let file = format!("cargo{}", std::env::consts::EXE_SUFFIX);
    let named = std::env::var_os("CARGO").map(PathBuf::from).filter(|path| path.is_file());
    let on_path = || std::env::var_os("PATH").and_then(|paths| std::env::split_paths(&paths).map(|dir| dir.join(&file)).find(|path| path.is_file()));
    let home = || {
        let cargo_home = std::env::var_os("CARGO_HOME").map(PathBuf::from);
        let user = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(|home| PathBuf::from(home).join(".cargo"));
        [cargo_home, user].into_iter().flatten().map(|dir| dir.join("bin").join(&file)).find(|path| path.is_file())
    };
    named.or_else(on_path).or_else(home)
}

/// Where the Final kind builds in for the engine in `engine`: [`FINAL_TARGET_FOLDER`]
/// in Cargo's target folder (`CARGO_TARGET_DIR`, from the folder this program was
/// started in as Cargo reads it, else the engine's `target/`).
pub fn final_target_dir(engine: &Path) -> PathBuf {
    let target = match std::env::var_os("CARGO_TARGET_DIR").filter(|dir| !dir.is_empty()) {
        Some(dir) => std::path::absolute(PathBuf::from(dir)).unwrap_or_else(|_| engine.join("target")),
        None => engine.join("target"),
    };
    target.join(FINAL_TARGET_FOLDER)
}

/// The run of Cargo that builds the game's program as the Final kind, for the
/// engine in `engine`, into `target`: optimised (`--release`), with the `final`
/// feature and the engine's own optional ones it was built with (videos), never
/// `profiler`. It runs in the engine's folder, so the engine's own Cargo settings
/// (`.cargo/config.toml`: its linker) are used wherever the editor was started, and
/// without `CARGO_BUILD_TARGET`, which would put the program in another folder.
pub fn final_program_step(cargo: &Path, engine: &Path, target: &Path) -> BuildStep {
    let mut features = vec!["final"];
    if cfg!(feature = "video-ffmpeg") {
        features.push("video-ffmpeg");
    }
    let args = [
        "build",
        "--release",
        "--manifest-path",
        &engine.join("Cargo.toml").display().to_string(),
        "--package",
        GAME_PROGRAM_PACKAGE,
        "--bin",
        GAME_PROGRAM_PACKAGE,
        "--features",
        &features.join(","),
        "--target-dir",
        &target.display().to_string(),
        "--color",
        "never",
    ];
    BuildStep {
        name: "build the game's program".into(),
        program: cargo.to_path_buf(),
        args: args.map(String::from).to_vec(),
        dir: Some(engine.to_path_buf()),
        env_removed: vec!["CARGO_BUILD_TARGET".into()],
        env_added: Vec::new(),
    }
}

/// The program [`final_program_step`] builds into `target`.
pub fn final_program(target: &Path) -> PathBuf {
    target.join("release").join(format!("{GAME_PROGRAM_PACKAGE}{}", std::env::consts::EXE_SUFFIX))
}

/// What the Final kind built: the program, and the folder of the game's C++ (none
/// without C++).
#[derive(Clone, Debug, PartialEq)]
pub(super) struct FinalBuilt {
    pub program: PathBuf,
    pub binaries: Option<PathBuf>,
}

/// Builds the game's program from `engine` and the C++ of the game in `project` (if
/// it has a `CMakeLists.txt`), each said to `progress` as it starts and line by line.
pub(super) fn build_final(engine: &EngineSource, project: &Path, progress: &mut dyn FnMut(ExportEvent)) -> Result<FinalBuilt, String> {
    let EngineSource { folder: engine, target } = engine;
    if !engine.join("Cargo.toml").is_file() {
        return Err(format!(
            "The engine's source isn't in {} (the Final kind builds the game's program from it): export the Development kind, or build the editor from the engine's source",
            engine.display()
        ));
    }
    let cargo = find_cargo().ok_or("Cargo wasn't found: install Rust (rustup.rs) to export the Final kind, or export the Development kind")?;
    run(vec![final_program_step(&cargo, engine, target)], "the game's program", progress)?;
    let program = final_program(target);
    let binaries = match project.join("CMakeLists.txt").is_file() {
        true => {
            let cmake = nos_build_tool::find_cmake().ok_or_else(nos_build_tool::no_cmake)?;
            run(GameBuild::final_of_project(project).steps(&cmake), "the game's C++", progress)?;
            Some(nos_build_tool::final_binaries(project))
        }
        false => None,
    };
    Ok(FinalBuilt { program, binaries })
}

/// Runs `steps`, `what` they build said first; why one failed with the last lines
/// they said.
pub(super) fn run(steps: Vec<BuildStep>, what: &str, progress: &mut dyn FnMut(ExportEvent)) -> Result<(), String> {
    progress(ExportEvent::Building(what.into()));
    let mut last = std::collections::VecDeque::new();
    nos_build_tool::run_steps(steps, |line| {
        if last.len() == LINES_KEPT {
            last.pop_front();
        }
        last.push_back(line.to_string());
        progress(ExportEvent::BuildSaid(line.to_string()));
    })
    .map_err(|why| {
        let said: Vec<String> = last.into_iter().filter(|line| !line.trim().is_empty()).collect();
        let mut letters = why.chars();
        let why = letters.next().map(|first| first.to_uppercase().chain(letters).collect()).unwrap_or(why);
        if said.is_empty() { why } else { format!("{why}:\n{}", said.join("\n")) }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_program_is_built_optimised_with_final_and_never_profiler() {
        let (cargo, engine, target) = (Path::new("cargo.exe"), Path::new("D:/engine"), Path::new("D:/engine/target/final"));
        let step = final_program_step(cargo, engine, target);
        assert_eq!(step.program, cargo);
        assert_eq!(step.dir.as_deref(), Some(engine), "in the engine's folder, with its .cargo/config.toml");
        assert_eq!(step.env_removed, ["CARGO_BUILD_TARGET"], "the program where final_program looks");
        let args = step.args.join(" ");
        for wanted in ["build --release", "--package nos_game --bin nos_game", "--target-dir D:/engine/target/final", "--color never"] {
            assert!(args.contains(wanted), "{wanted}: {args}");
        }
        assert!(args.contains(&format!("--manifest-path {}", engine.join("Cargo.toml").display())), "{args}");
        let features = &step.args[step.args.iter().position(|a| a == "--features").unwrap() + 1];
        assert!(features.split(',').any(|f| f == "final"), "{features}");
        assert!(!args.contains("profiler") && !args.contains("--all-features"), "{args}");
        assert_eq!(final_program(target), target.join("release").join(format!("nos_game{}", std::env::consts::EXE_SUFFIX)));
    }

    #[test]
    fn it_builds_beside_the_engines_own_builds_and_from_the_engines_source() {
        let engine = Path::new("D:/engine");
        let target = final_target_dir(engine);
        assert_eq!(target.file_name().unwrap(), FINAL_TARGET_FOLDER);
        match std::env::var_os("CARGO_TARGET_DIR").filter(|dir| !dir.is_empty()) {
            Some(dir) => assert_eq!(target, std::path::absolute(PathBuf::from(dir)).unwrap().join("final")),
            None => assert_eq!(target, engine.join("target/final")),
        }
        let source = engine_source_dir();
        assert!(source.join("Cargo.toml").is_file() && source.join("crates/nos_game/Cargo.toml").is_file(), "{}", source.display());
    }

    #[test]
    fn an_engine_without_its_source_says_so_before_anything_runs() {
        let dir = std::env::temp_dir().join(format!("nos_final_no_source_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut said = Vec::new();
        let engine = EngineSource { folder: dir.clone(), target: dir.join("target") };
        let why = build_final(&engine, &dir, &mut |event| said.push(event)).unwrap_err();
        assert!(why.contains("The engine's source isn't in") && why.contains("Development"), "{why}");
        assert!(said.is_empty(), "{said:?}");
        let _ = std::fs::remove_dir_all(dir);
    }
}
