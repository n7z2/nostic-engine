//! The build tool for C++ games: builds a game's C++ into the library the editor
//! and the game's exe load (`Binaries/<Name>.dll` beside the game's
//! `CMakeLists.txt`, which uses the engine's `cmake/NosGame.cmake`), as Unreal's
//! build tool builds a project's game module. It runs CMake: set up the build
//! folder, then build one configuration.
//!
//! CMake is the one named by the `CMAKE` environment variable, else the one on the
//! PATH, else the one Visual Studio brings with its C++ workload (found with
//! Visual Studio's own `vswhere`), so nothing more needs installing beside Visual
//! Studio.
//!
//! ```ignore
//! let build = nos_build_tool::GameBuild::new("my_game", "my_game/build", "RelWithDebInfo");
//! let output = nos_build_tool::build_game(&build)?;
//! ```
//!
//! As a program, `nos_build_tool <the game's folder>` builds a game from the
//! command line or a script ([`run`]), with no Rust in the game's folder. The
//! editor builds in the background instead ([`job::BuildJob`], with
//! [`GameBuild::steps`]) and lists the errors and warnings ([`messages`]); its
//! Tools > New C++ Class makes a class's files ([`new_class`]).

pub mod job;
pub mod messages;
pub mod new_class;

pub use job::{BuildEnd, BuildEvent, BuildJob, BuildStep};
pub use messages::{parse_output, BuildMessage, MessageParser, Severity};
pub use new_class::{ClassFiles, GameSources, NewClass, ParentClass};

use std::{
    fmt,
    path::{Path, PathBuf},
    process::Command,
};

/// The environment variable that names the CMake to use, before the PATH's and
/// Visual Studio's.
pub const CMAKE_VARIABLE: &str = "CMAKE";

/// CMake's build folder, in a game's folder beside its CMakeLists.txt, shared by
/// the editor, this program and the command line; another on Linux, as a
/// folder CMake set up on Windows (the same disk, seen from WSL) can't be used
/// there. Unreal: `Intermediate/Build/Win64`, `Intermediate/Build/Linux`.
pub const BUILD_FOLDER: &str = if cfg!(windows) { "build" } else { "build-linux" };
/// The configuration built: optimised, with what a debugger needs (Unreal's
/// Development).
pub const BUILD_CONFIG: &str = "RelWithDebInfo";
/// The folder in [`BUILD_FOLDER`] the game's C++ is built in for a game handed out
/// (Export Game's Final kind): CMake's own, the library in its `Binaries/`, so the
/// editor's library in the game's `Binaries/` is never replaced by it. Unreal:
/// `Intermediate/Build/Win64/<Game>/Shipping`.
pub const FINAL_FOLDER: &str = "Final";
/// The configuration built for a game handed out: optimised, without what a
/// debugger needs (Unreal's Shipping).
pub const FINAL_CONFIG: &str = "Release";
/// `NosGame.cmake`'s setting for the folder the library is built into (the game's
/// `Binaries/` without it).
const BINARIES_SETTING: &str = "NOS_BINARIES_DIR";
/// `NosGame.cmake`'s setting for the engine's header tool to run.
const HEADER_TOOL_SETTING: &str = "NOS_HEADER_TOOL";

/// Where Visual Studio keeps its CMake, in its installation folder.
const VISUAL_STUDIO_CMAKE: &str = r"Common7\IDE\CommonExtensions\Microsoft\CMake\CMake\bin\cmake.exe";

/// The CMake to use: [`CMAKE_VARIABLE`]'s, the PATH's, or the newest Visual
/// Studio's; none if there's none.
pub fn find_cmake() -> Option<PathBuf> {
    if let Some(named) = std::env::var_os(CMAKE_VARIABLE).filter(|path| !path.is_empty()) {
        return Some(PathBuf::from(named));
    }
    on_path("cmake").or_else(visual_studio_cmake)
}

fn on_path(name: &str) -> Option<PathBuf> {
    let file = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    std::env::split_paths(&std::env::var_os("PATH")?).map(|dir| dir.join(&file)).find(|path| path.is_file())
}

/// Visual Studio's CMake ("C++ CMake tools for Windows", part of its C++
/// workload), from the newest installation that has it.
fn visual_studio_cmake() -> Option<PathBuf> {
    vswhere(&["-products", "*", "-prerelease", "-sort", "-find", VISUAL_STUDIO_CMAKE])
}

/// The newest Visual Studio's own program (`devenv.exe`), to open a file in;
/// none if there's none (Build Tools have none). Found with `vswhere`.
pub fn find_visual_studio() -> Option<PathBuf> {
    vswhere(&["-prerelease", "-sort", "-property", "productPath"]).filter(|path| {
        path.file_name().is_some_and(|name| name.eq_ignore_ascii_case("devenv.exe"))
    })
}

/// The first file Visual Studio's `vswhere` names that's there.
fn vswhere(args: &[&str]) -> Option<PathBuf> {
    if !cfg!(windows) {
        return None;
    }
    let program_files = std::env::var_os("ProgramFiles(x86)").map(PathBuf::from)?;
    let vswhere = program_files.join(r"Microsoft Visual Studio\Installer\vswhere.exe");
    let mut command = Command::new(vswhere);
    command.args(args);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW, from the editor too.
        command.creation_flags(0x0800_0000);
    }
    let output = command.output().ok()?;
    String::from_utf8_lossy(&output.stdout).lines().map(|line| PathBuf::from(line.trim())).find(|path| path.is_file())
}

/// `path` as CMake reads it in a setting: with `/`, as a `\` could start an escape.
pub fn cmake_path(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

/// One build of a game's C++: its folder (with `CMakeLists.txt`), the folder CMake
/// builds in, the configuration (`Debug`, `RelWithDebInfo`, `Release`) and
/// settings for CMake (`-D`).
#[derive(Clone, Debug, PartialEq)]
pub struct GameBuild {
    pub source: PathBuf,
    pub build_dir: PathBuf,
    pub config: String,
    pub settings: Vec<(String, String)>,
}

impl GameBuild {
    pub fn new(source: impl Into<PathBuf>, build_dir: impl Into<PathBuf>, config: impl Into<String>) -> Self {
        Self { source: source.into(), build_dir: build_dir.into(), config: config.into(), settings: Vec::new() }
    }

    /// The build of the game in `project` as the editor and this program make
    /// it, both the same, so neither builds again what the other built: in its
    /// [`BUILD_FOLDER`], [`BUILD_CONFIG`], with the header tool of the engine
    /// this program is part of (beside its exe), else the one `NosGame.cmake`
    /// finds (said each time: CMake keeps the last setting).
    pub fn of_project(project: &Path) -> Self {
        let beside = std::env::current_exe().ok().and_then(|exe| Some(exe.parent()?.to_path_buf()));
        Self::of_project_with(project, beside.as_deref())
    }

    fn of_project_with(project: &Path, engine: Option<&Path>) -> Self {
        let tool = engine.map(|dir| dir.join(format!("nos_header_tool{}", std::env::consts::EXE_SUFFIX)));
        let tool = tool.filter(|file| file.is_file()).map(|file| cmake_path(&file)).unwrap_or_default();
        Self::new(project, project.join(BUILD_FOLDER), BUILD_CONFIG).set(HEADER_TOOL_SETTING, tool)
    }

    /// The build of the game in `project` that's handed out (Export Game's Final
    /// kind): as [`of_project`](Self::of_project)'s, in [`FINAL_CONFIG`], in a
    /// folder of its own ([`FINAL_FOLDER`]) and into its own `Binaries/`
    /// ([`final_binaries`]).
    pub fn final_of_project(project: &Path) -> Self {
        let mut build = Self::of_project(project);
        build.build_dir = build.build_dir.join(FINAL_FOLDER);
        build.config = FINAL_CONFIG.into();
        let binaries = cmake_path(&final_binaries(project));
        build.set(BINARIES_SETTING, binaries)
    }

    /// A setting for CMake (`-DNAME=value`), as the game's `CMakeLists.txt` or
    /// `NosGame.cmake` reads it. A path: [`cmake_path`].
    pub fn set(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.settings.push((name.into(), value.into()));
        self
    }

    /// CMake's arguments to set the build folder up (or bring it up to date).
    pub fn configure_args(&self) -> Vec<String> {
        let mut args = vec![
            "-S".to_string(),
            self.source.display().to_string(),
            "-B".to_string(),
            self.build_dir.display().to_string(),
            // Single-configuration generators (Ninja, Makefiles) build this one.
            format!("-DCMAKE_BUILD_TYPE={}", self.config),
        ];
        args.extend(self.settings.iter().map(|(name, value)| format!("-D{name}={value}")));
        args
    }

    /// CMake's arguments to build it.
    pub fn build_args(&self) -> Vec<String> {
        let dir = self.build_dir.display().to_string();
        vec!["--build".into(), dir, "--config".into(), self.config.clone(), "--parallel".into()]
    }

    /// The two runs of `cmake` that build it, "set up" and "build", for a
    /// [`BuildJob`] (Unreal: the editor running UnrealBuildTool).
    pub fn steps(&self, cmake: &Path) -> Vec<BuildStep> {
        [("set up the game's C++", self.configure_args()), ("build the game's C++", self.build_args())]
            .into_iter()
            .map(|(name, args)| BuildStep { name: name.into(), program: cmake.to_path_buf(), args, ..Default::default() })
            .collect()
    }
}

/// Where [`GameBuild::final_of_project`] puts the game's library and what's built
/// with it: in its own build folder.
pub fn final_binaries(project: &Path) -> PathBuf {
    project.join(BUILD_FOLDER).join(FINAL_FOLDER).join("Binaries")
}

/// A build that didn't work: what went wrong, and what CMake and the compiler said.
#[derive(Clone, Debug, PartialEq)]
pub struct BuildError {
    pub message: String,
    pub output: String,
}

impl fmt::Display for BuildError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(&self.message)?;
        if !self.output.trim().is_empty() {
            write!(f, "\n{}", self.output.trim_end())?;
        }
        Ok(())
    }
}

impl std::error::Error for BuildError {}

/// Builds `build` with the CMake [`find_cmake`] finds: sets its build folder up,
/// then builds. Gives what CMake and the compiler said (warnings among it).
pub fn build_game(build: &GameBuild) -> Result<String, BuildError> {
    let cmake = find_cmake().ok_or_else(|| BuildError { message: no_cmake(), output: String::new() })?;
    build_game_with(&cmake, build)
}

/// What's said when [`find_cmake`] finds none.
pub fn no_cmake() -> String {
    format!(
        "CMake wasn't found: install Visual Studio's \"Desktop development with C++\" (it brings CMake), \
         or CMake itself, or set {CMAKE_VARIABLE} to its cmake.exe"
    )
}

/// [`build_game`] with this CMake.
pub fn build_game_with(cmake: &Path, build: &GameBuild) -> Result<String, BuildError> {
    if !build.source.join("CMakeLists.txt").is_file() {
        return Err(BuildError {
            message: format!("{} has no CMakeLists.txt to build the game's C++ with", build.source.display()),
            output: String::new(),
        });
    }
    let mut said = String::new();
    for (step, args) in [("set up", build.configure_args()), ("build", build.build_args())] {
        let output = Command::new(cmake).args(&args).output().map_err(|e| BuildError {
            message: format!("couldn't run CMake ({}): {e}", cmake.display()),
            output: said.clone(),
        })?;
        said.push_str(&String::from_utf8_lossy(&output.stdout));
        said.push_str(&String::from_utf8_lossy(&output.stderr));
        if !output.status.success() {
            return Err(BuildError {
                message: format!("CMake couldn't {step} the game's C++ ({})", build.source.display()),
                output: said,
            });
        }
    }
    Ok(said)
}

/// The program: builds the C++ of the game whose folder is its one argument
/// ([`GameBuild::of_project`]), each line given to `say` as it's said. A game
/// without C++ (no `CMakeLists.txt`) is fine, with nothing to build. Why it
/// couldn't, in words. Unreal: `Build.bat`, UnrealBuildTool's command line.
pub fn run(args: &[String], mut say: impl FnMut(&str)) -> Result<(), String> {
    let [project] = args else {
        return Err("give it the game's folder: nos_build_tool my_game".to_string());
    };
    let project = std::path::absolute(project).map_err(|e| format!("\"{project}\" isn't a folder: {e}"))?;
    if !project.is_dir() {
        return Err(format!("there's no folder {}", project.display()));
    }
    if !project.join("CMakeLists.txt").is_file() {
        say(&format!("{} has no CMakeLists.txt: no C++ to build", project.display()));
        return Ok(());
    }
    let cmake = find_cmake().ok_or_else(no_cmake)?;
    run_steps(GameBuild::of_project(&project).steps(&cmake), say)
}

/// Runs `steps` one after the other and waits for them ([`BuildJob`]), each line
/// they say given to `say` as it's said; why one failed, in words.
pub fn run_steps(steps: Vec<BuildStep>, mut say: impl FnMut(&str)) -> Result<(), String> {
    let mut job = BuildJob::start(steps);
    loop {
        for event in job.wait(std::time::Duration::from_millis(100)) {
            match event {
                BuildEvent::Step(_) => {}
                BuildEvent::Line(line) => say(&line),
                BuildEvent::Finished(BuildEnd::Succeeded) => return Ok(()),
                BuildEvent::Finished(BuildEnd::Failed(why)) => return Err(why),
                BuildEvent::Finished(BuildEnd::Cancelled) => return Err("the build was cancelled".to_string()),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_projects_build_is_the_same_everywhere_with_its_engines_header_tool() {
        let dir = std::env::temp_dir().join(format!("nos_build_tool_project_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let game = Path::new("game");
        let none = GameBuild::of_project_with(game, Some(&dir));
        assert_eq!((none.build_dir.clone(), none.config.as_str()), (game.join(BUILD_FOLDER), "RelWithDebInfo"));
        assert_eq!(none.settings, [("NOS_HEADER_TOOL".to_string(), String::new())], "not the one kept from before");
        let tool = dir.join(format!("nos_header_tool{}", std::env::consts::EXE_SUFFIX));
        std::fs::write(&tool, "").unwrap();
        let with = GameBuild::of_project_with(game, Some(&dir));
        assert_eq!(with.settings, [("NOS_HEADER_TOOL".to_string(), cmake_path(&tool))]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_program_says_what_it_cant_build() {
        let dir = std::env::temp_dir().join(format!("nos_build_tool_run_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut said = Vec::new();
        let mut run_on = |args: &[&Path]| {
            let args: Vec<String> = args.iter().map(|a| a.display().to_string()).collect();
            run(&args, |line| said.push(line.to_string()))
        };
        assert!(run_on(&[]).unwrap_err().contains("the game's folder"));
        assert!(run_on(&[&dir.join("nowhere")]).unwrap_err().starts_with("there's no folder"));
        assert_eq!(run_on(&[&dir]), Ok(()), "a game without C++");
        assert!(said[0].ends_with("no C++ to build"), "{said:?}");
        let gone = BuildStep { name: "build".into(), program: dir.join("gone.exe"), ..Default::default() };
        assert!(run_steps(vec![gone], |_| {}).is_err(), "a step that can't run");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn cmake_is_given_the_folders_the_configuration_and_the_settings() {
        let build = GameBuild::new("game", "game/build", "Release").set("NOS_SOMETHING", cmake_path(Path::new(r"C:\a\b")));
        assert_eq!(build.configure_args(), ["-S", "game", "-B", "game/build", "-DCMAKE_BUILD_TYPE=Release", "-DNOS_SOMETHING=C:/a/b"]);
        assert_eq!(build.build_args(), ["--build", "game/build", "--config", "Release", "--parallel"]);
        let steps = build.steps(Path::new("cmake.exe"));
        assert_eq!(steps.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["set up the game's C++", "build the game's C++"]);
        assert_eq!((steps[0].args.clone(), steps[1].args.clone()), (build.configure_args(), build.build_args()));
    }

    #[test]
    fn the_final_build_is_release_in_a_folder_of_its_own_with_its_own_binaries() {
        let game = Path::new("game");
        let usual = GameBuild::of_project(game);
        let handed_out = GameBuild::final_of_project(game);
        assert_eq!(handed_out.build_dir, game.join(BUILD_FOLDER).join("Final"));
        assert_eq!(handed_out.config, "Release");
        assert_eq!(final_binaries(game), game.join(BUILD_FOLDER).join("Final").join("Binaries"));
        assert_eq!(handed_out.settings[..usual.settings.len()], usual.settings[..], "the same header tool");
        assert_eq!(handed_out.settings.last(), Some(&("NOS_BINARIES_DIR".to_string(), cmake_path(&final_binaries(game)))));
        assert!(handed_out.configure_args().contains(&format!("-DNOS_BINARIES_DIR={}", cmake_path(&final_binaries(game)))));
        assert!(!usual.configure_args().iter().any(|a| a.contains("NOS_BINARIES_DIR")), "the editor's goes into Binaries/");
    }

    #[test]
    fn a_folder_without_cmake_lists_says_so() {
        let dir = std::env::temp_dir().join(format!("nos_build_tool_empty_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let error = build_game_with(Path::new("cmake"), &GameBuild::new(&dir, dir.join("build"), "Release")).unwrap_err();
        assert!(error.message.contains("has no CMakeLists.txt"), "{error}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_cmake_that_isnt_there_says_so() {
        let dir = std::env::temp_dir().join(format!("nos_build_tool_no_cmake_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("CMakeLists.txt"), "").unwrap();
        let error = build_game_with(&dir.join("no-cmake-here.exe"), &GameBuild::new(&dir, dir.join("build"), "Release")).unwrap_err();
        assert!(error.message.starts_with("couldn't run CMake"), "{error}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
