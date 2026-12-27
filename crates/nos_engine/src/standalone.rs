//! A project's game run by a tool as a program of its own, beside the tool and
//! without it: the game's own game program, or the engine's (`nos_game`) for a game
//! without Rust code, on a level that needn't be saved (the editor's Play > In Its Own Program). Unreal: Standalone Game, what
//! `UEditorEngine` does for `EPlaySessionDestinationType::NewProcess`.
//!
//! - **The level** is handed over in a temporary copy, under its own name, in a
//!   folder of this run's own in the system's temp folder; its file is never
//!   touched. Everything else (assets, settings, C++) is the project's.
//!   Data assets changed and not saved go over in such a copy too.
//! - **The program** is asked which engine it was made from first
//!   ([`VERSION_FLAG`]): one built before the tool was could read the level
//!   differently, or refuse the game's C++.
//! - **What it says** goes into a log beside the copy, as it has no console. Both go
//!   when the game is closed; when it ended with an error the log stays, for a day.
//! - It goes on when the tool ends first. The folder is then cleared by the next
//!   tool ([`clear_leftovers`]): a log still open to write is a game still running.
//!
//! The game's C++ is a copy in each program too (`actor::cpp_game`), so it can be
//! built and hot reloaded while any number of them run.

use std::{
    collections::BTreeMap,
    ffi::OsString,
    fs::File,
    io::{self, Read},
    path::{Path, PathBuf},
    process::{Child, Command, ExitStatus, Stdio},
    sync::{
        mpsc::{self, Receiver, TryRecvError},
        Mutex,
    },
    time::{Duration, Instant},
};

use bevy::prelude::*;

use crate::{
    actor::{
        cpp::NOS_API_VERSION,
        cpp_game::{made_lately, nobody_writes},
        start_play_at, DataAssets,
    },
    level::{CurrentLevel, Level, LEVEL_EXTENSION},
    player::PlayerController,
    project::{find_project, PROJECT_FLAG},
    saves::SAVE_FOLDER_FLAG,
    settings::{folder_name, USER_SETTINGS_FLAG},
};

/// The game program's flag for saying which engine it's made from
/// ([`engine_version`]) and ending, without opening a project.
pub const VERSION_FLAG: &str = "--engine-version";

/// The command line's flag for where the player is as the first level starts:
/// `--start-at x,y,z,turn`, in metres and degrees, at their feet.
pub const START_AT_FLAG: &str = "--start-at";

/// The command line's flag for a file of texts read instead of data assets' files
/// (`actor::DataAssets::read_instead`): those a tool hasn't saved yet, by path.
pub const DATA_FLAG: &str = "--data-instead";

/// This engine, as [`VERSION_FLAG`] prints it: its version and that of its C++
/// functions, so programs that say the same load the same C++. Not proof that they're
/// built from the same source: two builds of one version can still differ in what
/// they read of a level.
pub fn engine_version() -> String {
    format!("nos_engine {}, C++ API {NOS_API_VERSION}", env!("CARGO_PKG_VERSION"))
}

/// The engine's own game program's name (`crates/nos_game`): the one a project
/// without Rust code of its own plays in.
pub const ENGINE_GAME_PROGRAM: &str = "nos_game";

/// Where the game program called `name` is (without `.exe`): beside the program
/// running now. A game with Rust code has one of its own, built with its editor
/// (its package's `src/main.rs`); others play in [`ENGINE_GAME_PROGRAM`].
/// Unreal: the game target built beside the editor target.
pub fn game_program(name: &str) -> PathBuf {
    let here = std::env::current_exe().ok().and_then(|exe| exe.parent().map(Path::to_path_buf));
    here.unwrap_or_default().join(format!("{name}{}", std::env::consts::EXE_SUFFIX))
}

/// A game to start: what plays, and how.
#[derive(Clone, Debug)]
pub struct StandaloneRun {
    /// The game program ([`game_program`]): the game's own, or the engine's.
    pub program: PathBuf,
    /// The project's folder.
    pub project: PathBuf,
    /// The level it opens, as it is now; its name is the copy's.
    pub level: Level,
    /// The texts of data assets changed and not saved yet, by their paths in
    /// `assets/`, which it reads instead of their files.
    pub data: BTreeMap<String, String>,
    /// Where the player starts, if not where the level has them.
    pub start_at: Option<Transform>,
    /// The player's settings file it uses, if not the player's own.
    pub user_settings: Option<PathBuf>,
    /// The folder it saves in (`--save-folder`), if not the player's own: the
    /// editor's Play gives its own, so testing never touches a player's saves.
    pub save_folder: Option<PathBuf>,
    /// More for its command line.
    pub more_args: Vec<OsString>,
    /// The level's lightmaps' file ([`crate::lightmap`]), copied beside the
    /// level's copy so it reads them as the level opens.
    pub lightmaps: Option<PathBuf>,
    /// The level's navigation mesh's file ([`crate::nav::saved`]), copied beside
    /// the level's copy so play starts with it if it's of the level as it is.
    pub navigation: Option<PathBuf>,
}

impl StandaloneRun {
    /// Its command line, with the level's copy at `level` (and [`data`](Self::data)'s
    /// beside it): a list, so spaces and any letters in a path are safe.
    pub fn args(&self, level: &Path) -> Vec<OsString> {
        let mut args: Vec<OsString> = vec![PROJECT_FLAG.into(), self.project.clone().into(), "--level".into(), level.into()];
        if !self.data.is_empty() {
            args.extend([DATA_FLAG.into(), level.with_file_name(DATA_FILE).into()]);
        }
        if let Some(at) = &self.start_at {
            args.extend([START_AT_FLAG.into(), place_text(at).into()]);
        }
        if let Some(file) = &self.user_settings {
            args.extend([USER_SETTINGS_FLAG.into(), file.into()]);
        }
        if let Some(folder) = &self.save_folder {
            args.extend([SAVE_FOLDER_FLAG.into(), folder.into()]);
        }
        args.extend(self.more_args.iter().cloned());
        args
    }
}

/// Why a game wasn't started.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NotStarted {
    /// The game program isn't there.
    NoProgram(PathBuf),
    /// It's there, but made from another version of the engine (or so old that it
    /// can't say).
    OtherVersion(PathBuf),
    /// The folder isn't a project.
    NoProject(String),
    /// The copy or the program itself failed.
    Other(String),
}

/// What became of a game since it was last asked ([`StandaloneGame::poll`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StandaloneEvent {
    /// Its program runs.
    Started,
    NotStarted(NotStarted),
    /// It ended as it should: its window was closed, or it quit.
    Closed,
    /// It ended with an error: how, in words, and the log of what it said.
    Failed { how: String, log: PathBuf },
}

/// A game started as a program of its own. Dropping it leaves the game running.
pub struct StandaloneGame(State);

enum State {
    /// In a mutex only so it can be kept anywhere; it's only taken by `&mut self`.
    Starting(Mutex<Receiver<Result<Running, NotStarted>>>),
    Running(Running),
    Ended,
}

struct Running {
    child: Child,
    folder: PathBuf,
}

impl StandaloneGame {
    /// Starts `run` in the background; [`poll`](Self::poll) says how it goes.
    /// Several can run at once.
    pub fn start(run: StandaloneRun) -> Self {
        Self::start_in(run, folder_of_runs())
    }

    fn start_in(run: StandaloneRun, runs: PathBuf) -> Self {
        let (sender, receiver) = mpsc::channel();
        std::thread::spawn(move || {
            clear_leftovers_in(&runs);
            let project = find_project(&run.project).map_err(NotStarted::NoProject);
            let started = project.and_then(|project| {
                check_program(&run.program)?;
                launch(&StandaloneRun { project, ..run }, &runs)
            });
            let _ = sender.send(started);
        });
        Self(State::Starting(Mutex::new(receiver)))
    }

    /// What became of it since the last time, without waiting; each event once.
    pub fn poll(&mut self) -> Option<StandaloneEvent> {
        match &mut self.0 {
            State::Starting(started) => {
                let started = match started.get_mut().unwrap_or_else(|poisoned| poisoned.into_inner()).try_recv() {
                    Ok(started) => started,
                    Err(TryRecvError::Empty) => return None,
                    Err(TryRecvError::Disconnected) => Err(NotStarted::Other("starting it failed".into())),
                };
                let (state, event) = match started {
                    Ok(running) => (State::Running(running), StandaloneEvent::Started),
                    Err(why) => (State::Ended, StandaloneEvent::NotStarted(why)),
                };
                self.0 = state;
                Some(event)
            }
            State::Running(running) => {
                let how = match running.child.try_wait() {
                    Ok(None) => return None,
                    Ok(Some(status)) if status.success() => None,
                    Ok(Some(status)) => Some(how_it_ended(status)),
                    Err(e) => Some(format!("can't be followed: {e}")),
                };
                let folder = std::mem::take(&mut running.folder);
                self.0 = State::Ended;
                Some(match how {
                    None => {
                        let _ = std::fs::remove_dir_all(&folder); // else as a leftover
                        StandaloneEvent::Closed
                    }
                    Some(how) => {
                        remove_all_but_log(&folder);
                        StandaloneEvent::Failed { how, log: folder.join(LOG) }
                    }
                })
            }
            State::Ended => None,
        }
    }

    /// Whether [`poll`](Self::poll) has nothing more to say.
    pub fn has_ended(&self) -> bool {
        matches!(self.0, State::Ended)
    }

    /// Ends the game's program, by its own handle; `poll` then says it failed.
    /// Nothing if it isn't running (yet).
    pub fn stop(&mut self) {
        if let State::Running(running) = &mut self.0 {
            let _ = running.child.kill();
        }
    }
}

/// How a program that didn't end well ended, after "it".
fn how_it_ended(status: ExitStatus) -> String {
    match status.code() {
        // Windows' own errors (an access violation: 0xC0000005).
        Some(code) if code as u32 >> 28 == 0xC => format!("crashed (0x{code:08X})"),
        Some(code) => format!("ended with an error (exit code {code})"),
        None => "was stopped".into(),
    }
}

// ---------------------------------------------------------------------------
// The program
// ---------------------------------------------------------------------------

/// How long the game program may take to say its version: a virus scanner reads a
/// new one whole first.
const ANSWERS_WITHIN: Duration = Duration::from_secs(30);

/// Whether `program` is there and made from this engine.
fn check_program(program: &Path) -> Result<(), NotStarted> {
    if !program.is_file() {
        return Err(NotStarted::NoProgram(program.to_path_buf()));
    }
    let failed = |e: io::Error| NotStarted::Other(format!("{}: {e}", program.display()));
    let mut command = without_console(program);
    // One from before the flag finds no project beside it, and ends at once.
    let mut child = command.arg(VERSION_FLAG).arg("--unattended").stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(failed)?;
    let until = Instant::now() + ANSWERS_WITHIN;
    while child.try_wait().map_err(failed)?.is_none() {
        if Instant::now() > until {
            let _ = child.kill();
            let _ = child.wait();
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let mut said = Vec::new();
    if let Some(mut out) = child.stdout.take() {
        let _ = out.read_to_end(&mut said);
    }
    if String::from_utf8_lossy(&said).trim() == engine_version() {
        Ok(())
    } else {
        Err(NotStarted::OtherVersion(program.to_path_buf()))
    }
}

/// `program` to run with no console window popping up, and nothing to read.
fn without_console(program: &Path) -> Command {
    let mut command = Command::new(program);
    command.stdin(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

/// Writes the level's copy in a folder of its own in `runs`, and starts the game.
fn launch(run: &StandaloneRun, runs: &Path) -> Result<Running, NotStarted> {
    let folder = new_folder(runs).map_err(|e| NotStarted::Other(format!("{}: {e}", runs.display())))?;
    let start = || -> Result<Child, String> {
        // First, and open from here until the game ends: so it's no leftover.
        let log = File::create(folder.join(LOG)).map_err(|e| format!("its log: {e}"))?;
        let name = if run.level.name.trim().is_empty() { "Untitled" } else { &run.level.name };
        let level = folder.join(format!("{}.{LEVEL_EXTENSION}", folder_name(name)));
        run.level.save(&level)?;
        if let Some(lightmaps) = &run.lightmaps {
            std::fs::copy(lightmaps, crate::lightmap::lightmap_file(&level)).map_err(|e| format!("{}: {e}", lightmaps.display()))?;
        }
        if let Some(mesh) = &run.navigation {
            std::fs::copy(mesh, crate::nav::navigation_file(&level)).map_err(|e| format!("{}: {e}", mesh.display()))?;
        }
        if !run.data.is_empty() {
            let text = ron::to_string(&run.data).map_err(|e| e.to_string())?;
            std::fs::write(folder.join(DATA_FILE), text).map_err(|e| format!("its data files: {e}"))?;
        }
        let errors = log.try_clone().map_err(|e| format!("its log: {e}"))?;
        let mut command = without_console(&run.program);
        // A log without a terminal's colour codes.
        command.args(run.args(&level)).env("NO_COLOR", "1").stdout(log).stderr(errors);
        command.spawn().map_err(|e| format!("{}: {e}", run.program.display()))
    };
    match start() {
        Ok(child) => Ok(Running { child, folder }),
        Err(why) => {
            let _ = std::fs::remove_dir_all(&folder);
            Err(NotStarted::Other(why))
        }
    }
}

// ---------------------------------------------------------------------------
// The folders of the runs
// ---------------------------------------------------------------------------

/// What a game said, in its run's folder.
const LOG: &str = "game.log";

/// The texts of [`StandaloneRun::data`], in its run's folder.
const DATA_FILE: &str = "data.ron";

/// How long the log of a game that ended with an error is kept.
const LOGS_KEPT: Duration = Duration::from_secs(24 * 60 * 60);

/// Where each run has a folder: not in the project, so never in its version control.
fn folder_of_runs() -> PathBuf {
    std::env::temp_dir().join("nos_standalone")
}

fn new_folder(runs: &Path) -> io::Result<PathBuf> {
    std::fs::create_dir_all(runs)?;
    // The first number free: an earlier program may have had this one's id.
    for n in 0.. {
        let folder = runs.join(format!("{}-{n}", std::process::id()));
        match std::fs::create_dir(&folder) {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            made => return made.map(|()| folder),
        }
    }
    unreachable!("a number is free")
}

/// Removes what runs whose tool isn't there any more left behind: the levels'
/// copies, and the logs after a day. Not those of games still running, nor anything a
/// link there leads to.
pub fn clear_leftovers() {
    clear_leftovers_in(&folder_of_runs());
}

fn clear_leftovers_in(runs: &Path) {
    for entry in std::fs::read_dir(runs).into_iter().flatten().flatten().filter(|e| !is_link(e)) {
        let (folder, log) = (entry.path(), entry.path().join(LOG));
        match log.metadata() {
            // Just being made by another program, or half removed.
            Err(_) if made_lately(&entry) => {}
            Err(_) => drop(std::fs::remove_dir_all(&folder)),
            Ok(_) if !nobody_writes(&log) => {} // it runs
            Ok(log) => {
                let age = log.modified().ok().and_then(|at| at.elapsed().ok()).unwrap_or_default();
                if age > LOGS_KEPT {
                    let _ = std::fs::remove_dir_all(&folder);
                } else {
                    remove_all_but_log(&folder);
                }
            }
        }
    }
}

fn remove_all_but_log(folder: &Path) {
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        if entry.file_name() != LOG && !is_link(&entry) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// A link, or a junction: what it leads to isn't ours.
fn is_link(entry: &std::fs::DirEntry) -> bool {
    entry.file_type().map_or(true, |kind| kind.is_symlink())
}

// ---------------------------------------------------------------------------
// In the game: its data assets, and where the player starts
// ---------------------------------------------------------------------------

/// Has `assets` read the texts in the file after [`DATA_FLAG`] on the command line,
/// if it's there.
pub(crate) fn read_data_instead(args: &[String], assets: &mut DataAssets) {
    let Some(file) = args.iter().position(|a| a == DATA_FLAG).and_then(|i| args.get(i + 1)) else { return };
    let texts = std::fs::read_to_string(file).map_err(|e| e.to_string());
    match texts.and_then(|text| ron::from_str(&text).map_err(|e| e.to_string())) {
        Ok(texts) => assets.read_instead(texts),
        Err(why) => error!("{DATA_FLAG} {file}: {why}; the data files are read as saved"),
    }
}

/// Where the player is as the first level starts ([`START_AT_FLAG`]).
#[derive(Resource, Clone, Copy, Debug, PartialEq)]
pub(crate) struct StartAt(Transform);

/// A place as [`START_AT_FLAG`] takes it: the feet, and which way they're turned.
fn place_text(at: &Transform) -> String {
    let (feet, turn) = (at.translation, at.rotation.to_euler(EulerRot::YXZ).0.to_degrees());
    format!("{},{},{},{turn}", feet.x, feet.y, feet.z)
}

impl StartAt {
    /// The place after [`START_AT_FLAG`] on the command line, if it's one.
    pub(crate) fn in_args(args: &[String]) -> Option<Self> {
        let text = args.get(args.iter().position(|a| a == START_AT_FLAG)? + 1).map_or("", String::as_str);
        let numbers: Option<Vec<f32>> = text.split(',').map(|n| n.trim().parse().ok().filter(|n: &f32| n.is_finite())).collect();
        let Some(&[x, y, z, turn]) = numbers.as_deref() else {
            warn!("{START_AT_FLAG} {text}: expected x,y,z,turn in metres and degrees");
            return None;
        };
        Some(Self(Transform::from_xyz(x, y, z).with_rotation(Quat::from_rotation_y(turn.to_radians()))))
    }
}

/// Once the first level is there, before anything of the game sees the player.
pub(crate) fn put_player_at_start(world: &mut World) {
    if world.resource::<CurrentLevel>().generation == 0 {
        return;
    }
    let Some(StartAt(mut place)) = world.remove_resource() else { return };
    let mut players = world.query_filtered::<(Entity, &Transform), With<PlayerController>>();
    let Some((player, has)) = players.iter(world).next().map(|(player, has)| (player, *has)) else {
        warn!("{START_AT_FLAG}: the level has no player");
        return;
    };
    place.scale = has.scale;
    start_play_at(world, player, place);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        level::{LevelCommand, LevelObjectData, LevelPlugin, ObjectKind},
        project::PROJECT_FILE,
        testing::{floor, test_app_with},
    };

    /// A folder of this test's own, with a space and other letters in its name.
    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nos standalone é {name} {}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn level(name: &str) -> Level {
        let player = LevelObjectData::new("Player", Transform::IDENTITY, ObjectKind::Player);
        Level { objects: vec![floor(), player], ..Level::empty(name) }
    }

    /// A run of `program` on a project in `dir`.
    fn a_run(dir: &Path, program: PathBuf) -> StandaloneRun {
        let project = dir.join("My Game");
        std::fs::create_dir_all(project.join("assets/levels")).unwrap();
        std::fs::write(project.join(PROJECT_FILE), "()").unwrap();
        StandaloneRun { program, project, level: level("Old Hall"), data: BTreeMap::new(), start_at: None, user_settings: None, save_folder: None, more_args: Vec::new(), lightmaps: None, navigation: None }
    }

    fn folders(runs: &Path) -> Vec<PathBuf> {
        std::fs::read_dir(runs).into_iter().flatten().flatten().map(|e| e.path()).collect()
    }

    /// What `game` says next, waiting for it.
    fn next(game: &mut StandaloneGame) -> StandaloneEvent {
        let until = Instant::now() + Duration::from_secs(60);
        loop {
            if let Some(event) = game.poll() {
                return event;
            }
            assert!(Instant::now() < until, "nothing in a minute");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn the_command_line_is_a_list_with_each_path_whole() {
        let dir = folder("args");
        let mut run = a_run(&dir, "game".into());
        let copy = dir.join("Old Hall.level.ron");
        let project = run.project.clone().into_os_string();
        assert_eq!(run.args(&copy), [PROJECT_FLAG.into(), project.clone(), "--level".into(), copy.clone().into_os_string()]);
        let at = Transform::from_xyz(-1.25, 0.1, 7.0).with_rotation(Quat::from_rotation_y(-0.5));
        (run.start_at, run.user_settings, run.more_args) = (Some(at), Some("my settings.ron".into()), vec!["--unattended".into()]);
        run.save_folder = Some("my saves".into());
        let args = run.args(&copy);
        assert_eq!(args[6..], ["--user-settings", "my settings.ron", "--save-folder", "my saves", "--unattended"]);
        // Data assets not saved yet go beside the level's copy.
        run.data.insert("Items/Tape é.data.ron".into(), "(kind: \"Item\") // \"new\"\r\n".into());
        let data = dir.join(DATA_FILE);
        assert_eq!(run.args(&copy)[4..6], [DATA_FLAG.into(), data.clone().into_os_string()]);
        std::fs::write(&data, ron::to_string(&run.data).unwrap()).unwrap();
        let mut assets = DataAssets::default();
        read_data_instead(&[DATA_FLAG.to_owned(), data.to_str().unwrap().to_owned()], &mut assets);
        assert_eq!(*assets.read_instead_of_files(), run.data);
        read_data_instead(&[DATA_FLAG.to_owned(), "nowhere.ron".into()], &mut assets);
        read_data_instead(&[DATA_FLAG.to_owned()], &mut assets);
        assert_eq!(*assets.read_instead_of_files(), run.data, "as it was");
        // Read back by the game as it was given.
        let read: Vec<String> = args.iter().map(|a| a.to_str().unwrap().to_owned()).collect();
        let StartAt(start) = StartAt::in_args(&read).unwrap();
        assert_eq!(start.translation, at.translation);
        assert!(start.rotation.angle_between(at.rotation) < 1e-3);
        for wrong in [&["--start-at"][..], &["--start-at", "1,2,3"], &["--start-at", "1,2,x,4"], &["--start-at", "1,NaN,3,4"], &[]] {
            assert_eq!(StartAt::in_args(&wrong.iter().map(|a| a.to_string()).collect::<Vec<_>>()), None, "{wrong:?}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_game_program_is_looked_for_beside_this_one_under_its_name() {
        let here = std::env::current_exe().unwrap();
        let own = game_program("my_game");
        assert_eq!(own.parent(), here.parent());
        assert_eq!(own.file_name().unwrap().to_string_lossy(), format!("my_game{}", std::env::consts::EXE_SUFFIX));
        assert_eq!(game_program(ENGINE_GAME_PROGRAM).file_stem().unwrap(), "nos_game");
    }

    #[test]
    fn a_missing_or_other_program_isnt_started() {
        let dir = folder("program");
        let runs = dir.join("runs");
        let missing = dir.join("nos_game.exe");
        let mut game = StandaloneGame::start_in(a_run(&dir, missing.clone()), runs.clone());
        assert_eq!(next(&mut game), StandaloneEvent::NotStarted(NotStarted::NoProgram(missing)));
        assert!(game.has_ended() && game.poll().is_none(), "said once");
        // This test's own program knows no such flag, as a game program from before it.
        let other = std::env::current_exe().unwrap();
        let mut game = StandaloneGame::start_in(a_run(&dir, other.clone()), runs.clone());
        assert_eq!(next(&mut game), StandaloneEvent::NotStarted(NotStarted::OtherVersion(other)));
        assert!(folders(&runs).is_empty(), "nothing made for either");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_program_that_ends_with_an_error_leaves_its_log_and_no_level() {
        let dir = folder("error");
        let runs = dir.join("runs");
        // This test's own program, which ends with an error at flags it doesn't know.
        let mut run = a_run(&dir, std::env::current_exe().unwrap());
        // The level's lightmaps go beside its copy.
        let lightmaps = dir.join("Hall.lightmaps");
        std::fs::write(&lightmaps, b"baked").unwrap();
        run.lightmaps = Some(lightmaps);
        // And its navigation mesh.
        let mesh = dir.join("Hall.navmesh");
        std::fs::write(&mesh, b"built").unwrap();
        run.navigation = Some(mesh);
        let running = launch(&run, &runs).unwrap();
        assert_eq!(std::fs::read(running.folder.join("Old Hall.lightmaps")).unwrap(), b"baked");
        assert_eq!(std::fs::read(running.folder.join("Old Hall.navmesh")).unwrap(), b"built");
        let mut game = StandaloneGame(State::Running(running));
        let StandaloneEvent::Failed { how, log } = next(&mut game) else { panic!("it failed") };
        assert_eq!(how, "ended with an error (exit code 101)");
        assert!(std::fs::read_to_string(&log).unwrap().contains("project"), "what it said");
        let left: Vec<_> = folders(log.parent().unwrap());
        assert_eq!(left, [log], "the level's copy is gone");
        // No project, nothing made.
        let mut game = StandaloneGame::start_in(StandaloneRun { project: dir.join("nowhere"), ..run }, runs.clone());
        assert!(matches!(next(&mut game), StandaloneEvent::NotStarted(NotStarted::NoProject(_))));
        assert_eq!(folders(&runs).len(), 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn a_crash_and_an_exit_code_are_told_apart() {
        use std::os::windows::process::ExitStatusExt;
        let how = |code| how_it_ended(ExitStatus::from_raw(code));
        assert_eq!(how(0xC000_0005), "crashed (0xC0000005)");
        assert_eq!(how(1), "ended with an error (exit code 1)");
        assert_eq!(how(u32::MAX), "ended with an error (exit code -1)", "ended from outside");
    }

    #[cfg(windows)]
    #[test]
    fn leftovers_go_but_not_a_running_games() {
        let runs = folder("leftovers");
        let make = |name: &str| {
            let folder = runs.join(name);
            std::fs::create_dir_all(&folder).unwrap();
            level("Hall").save(&folder.join("Hall.level.ron")).unwrap();
            (folder.clone(), File::create(folder.join(LOG)).unwrap())
        };
        let (running, open) = make("1-0");
        let (ended, log) = make("2-0");
        drop(log);
        let (old, log) = make("3-0");
        log.set_modified(std::time::SystemTime::now() - LOGS_KEPT * 2).unwrap();
        drop(log);
        std::fs::create_dir(runs.join("4-0")).unwrap(); // another program is making it
        clear_leftovers_in(&runs);
        assert!(running.join("Hall.level.ron").exists());
        assert!(!ended.join("Hall.level.ron").exists() && ended.join(LOG).exists(), "its log may say why it ended");
        assert!(!old.exists() && runs.join("4-0").exists());
        drop(open);
        clear_leftovers_in(&runs);
        assert!(!running.join("Hall.level.ron").exists());
        assert!(new_folder(&runs).unwrap() != new_folder(&runs).unwrap(), "each run has its own");
        std::fs::remove_dir_all(&runs).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn leftovers_behind_a_link_stay() {
        let (runs, theirs) = (folder("links"), folder("links lead here"));
        std::fs::write(theirs.join("Mine.level.ron"), "mine").unwrap();
        let log = File::create(theirs.join(LOG)).unwrap();
        log.set_modified(std::time::SystemTime::now() - LOGS_KEPT * 2).unwrap();
        drop(log);
        let run = runs.join("1-0");
        std::fs::create_dir_all(&run).unwrap();
        drop(File::create(run.join(LOG)).unwrap());
        for link in [runs.join("2-0"), run.join("more")] {
            let made = Command::new("cmd").args(["/C", "mklink", "/J"]).arg(&link).arg(&theirs).stdout(Stdio::null()).status();
            assert!(made.unwrap().success() && link.join("Mine.level.ron").exists());
        }
        clear_leftovers_in(&runs);
        assert!(theirs.join("Mine.level.ron").exists() && theirs.join(LOG).exists());
        assert!(runs.join("2-0").exists() && run.join("more").exists(), "the links too");
        std::fs::remove_dir_all(&runs).unwrap();
        assert!(theirs.join("Mine.level.ron").exists());
        std::fs::remove_dir_all(&theirs).unwrap();
    }

    #[test]
    fn the_player_starts_where_the_command_line_says() {
        let dir = folder("start");
        let file = dir.join("Hall.level.ron");
        level("Hall").save(&file).unwrap();
        let mut app = test_app_with(60.0, LevelPlugin);
        app.insert_state(crate::EngineMode::Playing).init_resource::<crate::bake::BakeCountdown>();
        let at = Transform::from_xyz(4.0, 0.0, -3.0).with_rotation(Quat::from_rotation_y(0.5));
        app.insert_resource(StartAt(at));
        app.update();
        assert!(app.world().contains_resource::<StartAt>(), "no level yet");
        app.world_mut().send_event(LevelCommand::Load(file.clone()));
        app.update();
        let player = |app: &mut App| {
            let mut players = app.world_mut().query_filtered::<&Transform, With<PlayerController>>();
            *players.single(app.world()).unwrap()
        };
        assert!(player(&mut app).translation.distance(at.translation) < 0.05, "from the first frame");
        assert!(player(&mut app).rotation.angle_between(at.rotation) < 1e-3);
        // The next level starts where it has them.
        app.world_mut().send_event(LevelCommand::Load(file));
        app.update();
        assert!(player(&mut app).translation.length() < 0.05);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
