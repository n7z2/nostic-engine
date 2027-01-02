//! A game made ready to hand out: its program, settings, assets and C++ copied into
//! a folder of their own, without the editor or what only it uses (the game's C++
//! sources and build files, the editor's own `.editor`). The editor's Export >
//! Export Game. Unreal: Platforms > Package Project (the Automation Tool's
//! BuildCookRun staging a build), its levels chosen in Project Settings > Packaging.
//!
//! What it makes, in the folder chosen: `<Name>/` (the game's name, Project
//! Settings > Description), holding
//! - `<Name>.exe`: the engine's game program (`nos_game`), renamed; it opens the
//!   project beside it; the game's icon and Windows details (its name, version,
//!   company and copyright, Project Settings > Description) written into it
//!   ([`program_details`]);
//! - `project.ron`;
//! - `assets/`: only the files the game uses ([`assets_used`]: the levels exported,
//!   [`ProjectExport::levels`], with their navigation meshes and lightmaps, and what
//!   they, the project's settings, the game's data assets, its classes' defaults and
//!   [`ProjectExport::always_export`] name, and what those name), never hidden files
//!   (`.gitkeep`);
//! - `Binaries/`: the game's C++ library and the DLLs it ships, without what only a
//!   debugger or a linker reads (`.pdb`, `.lib`, `.exp`, `.ilk`);
//! - [`EXPORT_MARKER`], saying it's an export and of which engine;
//! - [`LEFT_OUT_FILE`], the game's assets left out and why, and the paths named
//!   that aren't there, so a missing asset can be traced.
//!
//! The program is asked first which engine it's made from, as Play > In Its Own
//! Program asks: one built before the engine changed could read the levels
//! differently, or refuse the game's C++. The copy is made beside, in
//! `<Name> (exporting)`, and only when it's whole takes the place of an earlier
//! export (moved aside to `<Name> (replaced)` first, deleted last, so a failed step
//! leaves it as it was). Each export carries a small file of its own,
//! [`EXPORT_MARKER`]: a folder is only ever replaced or cleared when it has it (or is
//! empty), so a folder of those names that isn't an export, and the game's own
//! folder, are never touched.
//!
//! Two kinds ([`BuildKind`], Project Settings > Export > Game Build, or the Export
//! dropdown): Development copies the game program beside the editor and the game's
//! `Binaries/` as they are; Final builds both for handing out first
//! ([`final_build`]: the program optimised without the `profiler` feature, with no
//! game console; the game's C++ in Release), then copies those.
//!
//! Before either, the navigation meshes of the levels exported that have Navigation
//! Bounds are built again where they aren't up to date, as Unreal builds paths
//! before packaging (Build All): by the game program beside the editor, run hidden
//! for it alone ([`crate::nav::build_levels`]), into a folder of the system's temp
//! folder; the export takes those in place of the meshes kept beside the levels, and
//! the game's own files stay as they are.
//!
//! Packing the assets into a few files is roadmap item 56's (cooking and packing).

pub mod assets_used;
pub mod final_build;
pub mod program_details;

pub use assets_used::{LeftOut, NotFound, ALWAYS_EXPORT, CREDITS_FILE};

use std::{
    path::{Component, Path, PathBuf},
    sync::{
        mpsc::{self, Receiver, TryRecvError},
        Mutex,
    },
};

use serde::{Deserialize, Serialize};

use crate::{
    actor::{cpp_game::BINARIES_DIR, ActorRegistry, DataRegistry},
    level::LEVEL_EXTENSION,
    nav::build_levels::{levels_with_bounds, LevelsNavigationBuild},
    physics::material::SURFACE_TYPES_FILE,
    project::{ProjectSettings, PROJECT_FILE},
    standalone::{check_program, NotStarted},
    ASSET_DIR,
};

/// Project Settings > Export: what goes into the game Export Game makes. Unreal:
/// Project Settings > Packaging (`UProjectPackagingSettings`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectExport {
    /// The levels the exported game has, as paths in `assets/`
    /// (`levels/MainMenu.level.ron`); empty: every level. The start level is
    /// always in. Unreal: List of maps to include in a packaged build
    /// (`UProjectPackagingSettings::MapsToCook`), every map when it's empty.
    pub levels: Vec<String>,
    /// Which kind of game is exported. Unreal: Project Settings > Packaging > Build
    /// Configuration, Platforms > Windows > Binary Configuration.
    pub build: BuildKind,
    /// Files and folders of `assets/` (`Music`) that always go in, with what
    /// they name: those game code opens by a path of its own at run time, which
    /// nothing else names. A folder with all that's in it, its folders too. Levels go
    /// in by [`levels`](Self::levels) only. Unreal: Project Settings > Packaging >
    /// Additional Asset Directories to Cook (`DirectoriesToAlwaysCook`) and
    /// Directories to Always Package.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub always_export: Vec<String>,
}

/// Which kind of game Export Game makes. Unreal: `EProjectPackagingBuildConfigurations`
/// (Development, Shipping).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum BuildKind {
    /// The game program beside the editor and the game's C++ as the editor built
    /// it: quick, to try the export out; the game's console opens.
    #[default]
    Development,
    /// Both built for handing out first ([`final_build`]): optimised, without what
    /// only measuring or a debugger needs, no game console.
    Final,
}

impl BuildKind {
    pub const ALL: [Self; 2] = [Self::Development, Self::Final];

    /// Its name, as the editor shows it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Development => "Development",
            Self::Final => "Final",
        }
    }
}

impl ProjectExport {
    /// As a new project has it, so `project.ron` doesn't write it.
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// The ending of the folder an export is made in before it takes its place.
pub const EXPORTING_SUFFIX: &str = " (exporting)";

/// The ending of the folder an earlier export is moved to while a new one takes
/// its place, deleted once it has.
pub const REPLACED_SUFFIX: &str = " (replaced)";

/// The file every export carries in its folder, saying what made it: only a folder
/// holding it (or an empty one) is ever replaced or cleared by an export. Unreal: the
/// manifests a packaged build has beside its exe.
pub const EXPORT_MARKER: &str = "exported_game.txt";

/// The file every export carries in its folder listing the game's assets left out
/// and why, and the paths something exported names that aren't in `assets/`. Unreal:
/// what the cook says in its log.
pub const LEFT_OUT_FILE: &str = "assets_left_out.txt";

/// Files of `Binaries/` an exported game doesn't need: a debugger's and a linker's.
const BUILD_ONLY: [&str; 4] = ["pdb", "lib", "exp", "ilk"];

/// An export to make.
#[derive(Clone, Debug)]
pub struct ExportGame {
    /// The project's folder (where its `project.ron` is).
    pub project: PathBuf,
    /// The engine's game program the exported game runs on
    /// ([`crate::standalone::game_program`]: the one beside the editor).
    pub program: PathBuf,
    /// The folder chosen: the game goes into a folder of its name in it.
    pub into: PathBuf,
    /// Which kind of game to make (the project's [`ProjectExport::build`], as the
    /// editor has it).
    pub build: BuildKind,
    /// Where the Final kind builds the game's program from, and into.
    pub engine: EngineSource,
    /// The texts the game's classes and kinds of data hold by default, in their code
    /// ([`class_defaults`]): what they name goes in, as Unreal cooks what a class's
    /// default object references. Empty: none followed.
    pub class_defaults: Vec<String>,
}

/// The engine's source the Final kind builds the game's program from, and the
/// folder Cargo builds it in.
#[derive(Clone, Debug, PartialEq)]
pub struct EngineSource {
    /// The engine's source folder (its workspace's `Cargo.toml`).
    pub folder: PathBuf,
    /// Cargo's target folder for it.
    pub target: PathBuf,
}

impl EngineSource {
    /// This engine's: the source it was built from
    /// ([`final_build::engine_source_dir`]), built in
    /// [`final_build::final_target_dir`].
    pub fn this_engine() -> Self {
        let folder = final_build::engine_source_dir();
        Self { target: final_build::final_target_dir(&folder), folder }
    }
}

/// An export made.
#[derive(Clone, Debug, PartialEq)]
pub struct ExportReport {
    /// The game's folder.
    pub folder: PathBuf,
    /// Its program, which a player starts.
    pub program: PathBuf,
    /// How many files, the program's included, and their size in bytes.
    pub files: usize,
    pub bytes: u64,
    /// The levels in it, as paths in `assets/`.
    pub levels: Vec<String>,
    /// The kind of game it is.
    pub build: BuildKind,
    /// The game's assets left out, and why ([`LEFT_OUT_FILE`] lists them).
    pub left_out: Vec<LeftOut>,
    /// Paths something exported names that aren't in the game's assets.
    pub not_found: Vec<NotFound>,
}

/// What became of an export since it was last asked ([`GameExport::poll`]).
#[derive(Clone, Debug, PartialEq)]
pub enum ExportEvent {
    /// This is being built: "the levels' navigation meshes"; the Final kind's "the
    /// game's program", "the game's C++".
    Building(String),
    /// A line of what the build said.
    BuildSaid(String),
    /// The program said it's of this engine; the files are being copied.
    Copying { files: usize },
    /// So many files copied, of how many, and their bytes so far.
    Copied { files: usize, of: usize, bytes: u64 },
    Done(ExportReport),
    /// Why it wasn't made, in words. Nothing of it is left, and an earlier export
    /// is as it was (unless it couldn't be taken away whole: said so).
    Failed(String),
}

/// An export made in the background. Unreal: the packaging task the editor follows
/// with its toast.
pub struct GameExport {
    /// In a mutex only so it can be kept in a resource; it's only taken by `&mut self`.
    events: Mutex<Receiver<ExportEvent>>,
    finished: bool,
}

impl GameExport {
    /// Starts `export` on a thread of its own; [`poll`](Self::poll) says how it goes.
    pub fn start(export: ExportGame) -> Self {
        let (sender, events) = mpsc::channel();
        std::thread::spawn(move || {
            let ended = export_game(&export, &mut |event| {
                let _ = sender.send(event);
            });
            let _ = sender.send(match ended {
                Ok(report) => ExportEvent::Done(report),
                Err(why) => ExportEvent::Failed(why),
            });
        });
        Self { events: Mutex::new(events), finished: false }
    }

    /// What happened since the last time, in order, without waiting.
    pub fn poll(&mut self) -> Vec<ExportEvent> {
        let events = self.events.get_mut().unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut said = Vec::new();
        loop {
            match events.try_recv() {
                Ok(event) => {
                    self.finished |= matches!(event, ExportEvent::Done(_) | ExportEvent::Failed(_));
                    said.push(event);
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    if !self.finished {
                        self.finished = true;
                        said.push(ExportEvent::Failed("The export stopped without saying why".into()));
                    }
                    break;
                }
            }
        }
        said
    }

    /// It ended, as made or failed (said once by [`poll`](Self::poll)).
    pub fn is_finished(&self) -> bool {
        self.finished
    }
}

/// Makes `export` now, telling `progress` how it goes: the folders and files
/// checked, the levels' navigation meshes built again where they aren't up to date,
/// the Final kind's program and C++ built, the program checked, then the files copied
/// ([`GameExport`] runs it in the background).
pub fn export_game(export: &ExportGame, progress: &mut dyn FnMut(ExportEvent)) -> Result<ExportReport, String> {
    let kind = export.build;
    if kind == BuildKind::Development {
        check_program(&export.program).map_err(|why| program_words(&why))?;
    }
    // What could stop it said before the builds, which take a while.
    let ready = prepare(export)?;
    let navigation = build_navigation(export, &ready, progress)?;
    let made = match kind {
        BuildKind::Development => copy_game(export, kind, &export.program, None, navigation.as_deref(), progress),
        BuildKind::Final => final_build::build_final(&export.engine, &ready.project, progress).and_then(|built| {
            check_program(&built.program).map_err(|why| program_words(&why))?;
            copy_game(export, kind, &built.program, built.binaries.as_deref(), navigation.as_deref(), progress)
        }),
    };
    if let Some(folder) = navigation {
        let _ = std::fs::remove_dir_all(folder);
    }
    made
}

/// The navigation meshes of the levels `ready` exports that have Navigation Bounds,
/// built again where they aren't up to date ([`crate::nav::build_levels`]) by the
/// game program beside the editor (asked which engine it's of first for the Final
/// kind; the Development kind has asked already), into a folder of the system's temp
/// folder: the folder, holding the meshes built at their places in `assets/`; none
/// without such a level.
fn build_navigation(export: &ExportGame, ready: &Prepared, progress: &mut dyn FnMut(ExportEvent)) -> Result<Option<PathBuf>, String> {
    let levels = levels_with_bounds(&ready.project.join(ASSET_DIR), &ready.plan.levels)?;
    if levels.is_empty() {
        return Ok(None);
    }
    if export.build == BuildKind::Final {
        check_program(&export.program).map_err(|why| program_words(&why))?;
    }
    let temp = std::env::temp_dir();
    clear_left_navigation_folders(&temp, LEFT_FOLDER_AGE);
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_nanos());
    let folder = temp.join(format!("{NAVIGATION_FOLDER_PREFIX}{}_{stamp}", std::process::id()));
    let step = navigation_step(&export.program, &ready.project, &folder, &levels);
    match final_build::run(vec![step], "the levels' navigation meshes", progress) {
        Ok(()) => Ok(Some(folder)),
        Err(why) => {
            let _ = std::fs::remove_dir_all(&folder);
            Err(why)
        }
    }
}

/// What the navigation build's log says (`RUST_LOG`): errors, and the warnings of
/// navigation and of opening levels (a file not read in time).
const NAVIGATION_LOG: &str = "error,nos_engine::nav=warn,nos_engine::level=warn";

/// The start of the name of the folder in the system's temp folder a navigation build
/// writes into ([`build_navigation`]), deleted after the export.
const NAVIGATION_FOLDER_PREFIX: &str = "nos_export_navigation_";

/// How old a navigation build's folder left in the temp folder (by an editor that
/// was closed during an export) must be to be deleted by the next export.
const LEFT_FOLDER_AGE: std::time::Duration = std::time::Duration::from_secs(24 * 60 * 60);

/// Deletes the folders in `temp` named as a navigation build's
/// ([`NAVIGATION_FOLDER_PREFIX`]) last changed more than `age` ago: left by an export
/// that was stopped. Only those: nothing else in the folder.
fn clear_left_navigation_folders(temp: &Path, age: std::time::Duration) {
    let Ok(entries) = std::fs::read_dir(temp) else { return };
    for entry in entries.flatten() {
        let ours = entry.file_name().to_string_lossy().starts_with(NAVIGATION_FOLDER_PREFIX);
        let old = entry.metadata().ok().filter(|m| m.is_dir()).and_then(|m| m.modified().ok()).and_then(|at| at.elapsed().ok()).is_some_and(|since| since > age);
        if ours && old {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

/// The run of the game's `program` that builds the navigation meshes of `levels`
/// (paths in `assets/`) of the game in `project` into `into`: hidden and silent; what
/// it says is what became of each level, with the errors (and navigation's warnings)
/// of its log (`RUST_LOG`), without colour codes (`NO_COLOR`), as the toast and the
/// Console show it.
pub fn navigation_step(program: &Path, project: &Path, into: &Path, levels: &[String]) -> nos_build_tool::BuildStep {
    let mut args = vec![crate::project::PROJECT_FLAG.to_string(), project.display().to_string(), "--unattended".into()];
    args.extend(LevelsNavigationBuild::args(into, levels));
    nos_build_tool::BuildStep {
        name: "build the levels' navigation meshes".into(),
        program: program.to_path_buf(),
        args,
        env_added: vec![("NO_COLOR".into(), "1".into()), ("RUST_LOG".into(), NAVIGATION_LOG.into())],
        ..Default::default()
    }
}

/// Why the game's program can't be used, in words.
fn program_words(why: &NotStarted) -> String {
    match why {
        NotStarted::NoProgram(file) => format!(
            "The engine's game program isn't there: {} (`cargo build` builds it beside the editor)",
            file.display()
        ),
        NotStarted::OtherVersion(file) => format!(
            "{} was built from another version of the engine than this editor (`cargo build` builds it again)",
            file.display()
        ),
        NotStarted::NoProject(why) | NotStarted::Other(why) => why.clone(),
    }
}

/// The game's name as a file's: what Windows doesn't allow in one left out; "Game"
/// if nothing is left.
pub fn exported_name(game: &str) -> String {
    let name: String = game.chars().filter(|c| !matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') && !c.is_control()).collect();
    let name = name.trim().trim_end_matches('.').trim();
    if name.is_empty() { "Game".into() } else { name.into() }
}

/// The files an export of `project` copies (its program aside): each one's file
/// and its place in the export, `/` between folders; the levels in it; the game's
/// assets left out, and why; and the paths named that aren't there.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ExportFiles {
    pub files: Vec<(PathBuf, String)>,
    pub levels: Vec<String>,
    pub left_out: Vec<LeftOut>,
    pub not_found: Vec<NotFound>,
}

/// What an export of the project in `project`, with these settings, copies (its
/// program aside): `project.ron` (and its `surface_types.ron`), the assets the game uses ([`assets_used`]; what
/// `class_defaults` names among them, [`ExportGame::class_defaults`]) and its
/// `Binaries/`; why it can't be made, in words: no start level, a level it names
/// missing.
pub fn files_to_export(project: &Path, settings: &ProjectSettings, class_defaults: &[String]) -> Result<ExportFiles, String> {
    let assets = project.join(ASSET_DIR);
    let start = settings.levels.start_level.trim().replace('\\', "/");
    if start.is_empty() {
        return Err("The game has no start level: choose one in Project Settings > Levels > Start Level".into());
    }
    if !assets.join(&start).is_file() {
        return Err(format!("The start level, {start}, isn't in the game's assets (Project Settings > Levels > Start Level)"));
    }
    let chosen: Vec<String> = settings.export.levels.iter().map(|l| l.trim().replace('\\', "/")).filter(|l| !l.is_empty()).collect();
    if let Some(missing) = chosen.iter().find(|level| !assets.join(level).is_file()) {
        return Err(format!("{missing} isn't in the game's assets (Project Settings > Export > Levels to Export)"));
    }
    let kept = |level: &str| chosen.is_empty() || level == start || chosen.iter().any(|c| c == level);
    let mut found = Vec::new();
    walk(&assets, "", &mut found).map_err(|e| format!("{}: {e}", assets.display()))?;
    let project_file = project.join(PROJECT_FILE);
    let project_text = std::fs::read_to_string(&project_file).unwrap_or_default();
    let roots = assets_used::Roots { is_exported_level: &kept, project_text: &project_text, class_defaults, always: &settings.export.always_export };
    let used = assets_used::assets_used(&found, &roots);
    let mut files = vec![(project_file, PROJECT_FILE.to_string())];
    // The game's surface types, beside its settings, where it has them.
    let surfaces = project.join(SURFACE_TYPES_FILE);
    if surfaces.is_file() {
        files.push((surfaces, SURFACE_TYPES_FILE.to_string()));
    }
    let mut levels = Vec::new();
    for (file, place) in used.taken.into_iter().map(|i| found[i].clone()) {
        if place.to_lowercase().ends_with(&format!(".{LEVEL_EXTENSION}")) {
            levels.push(place.clone());
        }
        files.push((file, format!("{ASSET_DIR}/{place}")));
    }
    let binaries = project.join(BINARIES_DIR);
    if binaries.is_dir() {
        let mut built = Vec::new();
        walk(&binaries, "", &mut built).map_err(|e| format!("{}: {e}", binaries.display()))?;
        files.extend(built.into_iter().filter(|(_, place)| !is_build_only(place)).map(|(file, place)| (file, format!("{BINARIES_DIR}/{place}"))));
    }
    Ok(ExportFiles { files, levels, left_out: used.left_out, not_found: used.not_found })
}

/// The texts the fields of the game's classes and kinds of data hold by default (in
/// their code), in lists and maps too, each once: for [`ExportGame::class_defaults`].
/// Unreal: what a class's default object references, which the cook takes.
pub fn class_defaults(classes: Option<&ActorRegistry>, data: Option<&DataRegistry>) -> Vec<String> {
    fn texts(value: &ron::Value, found: &mut std::collections::BTreeSet<String>) {
        match value {
            ron::Value::String(text) if !text.trim().is_empty() => {
                found.insert(text.clone());
            }
            ron::Value::Option(Some(inner)) => texts(inner, found),
            ron::Value::Seq(items) => items.iter().for_each(|item| texts(item, found)),
            ron::Value::Map(map) => map.iter().for_each(|(key, item)| {
                texts(key, found);
                texts(item, found);
            }),
            _ => {}
        }
    }
    let mut found = std::collections::BTreeSet::new();
    let classes = classes.into_iter().flat_map(|classes| classes.0.values().map(|class| &class.fields));
    let kinds = data.into_iter().flat_map(|kinds| kinds.0.values().map(|kind| &kind.fields));
    for fields in classes.chain(kinds) {
        fields.defaults.iter().for_each(|(_, value)| texts(value, &mut found));
    }
    found.into_iter().collect()
}

/// What [`LEFT_OUT_FILE`] says: the game's assets left out and why, and the paths
/// named that aren't in them.
pub fn left_out_list(left_out: &[LeftOut], not_found: &[NotFound]) -> String {
    let mut text = String::from(
        "The game's assets left out of this export, and why. Export Game takes only what the exported levels, the \
         game's settings, data assets and classes, and Project Settings > Export > Always Export name, and what \
         those name. A file game code opens by a path of its own goes in Always Export.\n\nLeft out:\n",
    );
    if left_out.is_empty() {
        text += "  nothing\n";
    }
    for one in left_out {
        text += &format!("  {}: {}\n", one.place, one.why);
    }
    text += "\nNamed, but not in the game's assets:\n";
    if not_found.is_empty() {
        text += "  nothing\n";
    }
    for one in not_found {
        text += &format!("  {}: named by {}\n", one.name, one.by);
    }
    text
}

impl ExportFiles {
    /// The game's `Binaries/` with the files in `folder` (another build of its C++)
    /// in place of those of the same name, and added beside them; what only a
    /// debugger or a linker reads left out.
    pub fn with_binaries_from(self, folder: &Path) -> Result<Self, String> {
        self.with_files_from(folder, BINARIES_DIR)
    }

    /// The game's `assets/` with the files in `folder` (navigation meshes built again,
    /// at their places in `assets/`) in place of those of the same name, and added
    /// beside them.
    pub fn with_assets_from(self, folder: &Path) -> Result<Self, String> {
        self.with_files_from(folder, ASSET_DIR)
    }

    /// The files in `folder` in place of those of the same name in the export's
    /// `under/`, and added there; what only a debugger or a linker reads left out.
    fn with_files_from(mut self, folder: &Path, under: &str) -> Result<Self, String> {
        let mut built = Vec::new();
        walk(folder, "", &mut built).map_err(|e| format!("{}: {e}", folder.display()))?;
        for (file, place) in built.into_iter().filter(|(_, place)| !is_build_only(place)) {
            let place = format!("{under}/{place}");
            match self.files.iter_mut().find(|(_, kept)| kept.eq_ignore_ascii_case(&place)) {
                Some(kept) => kept.0 = file,
                None => self.files.push((file, place)),
            }
        }
        Ok(self)
    }
}

/// A file only a debugger or a linker reads, by its ending.
fn is_build_only(place: &str) -> bool {
    let ending = place.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    BUILD_ONLY.contains(&ending.as_str())
}

/// Every file under `dir` but hidden ones (and what's in hidden folders), with its
/// place under it; in order, so an export is the same each time.
fn walk(dir: &Path, under: &str, found: &mut Vec<(PathBuf, String)>) -> std::io::Result<()> {
    let mut entries: Vec<_> = std::fs::read_dir(dir)?.collect::<Result<_, _>>()?;
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let place = if under.is_empty() { name } else { format!("{under}/{name}") };
        if entry.file_type()?.is_dir() {
            walk(&entry.path(), &place, found)?;
        } else {
            found.push((entry.path(), place));
        }
    }
    Ok(())
}

/// `path` whole, to compare with another: its `.` and `..` worked out, and the part
/// of it that exists followed through links and junctions as the file system does, so
/// a folder reached another way (a junction into the game's `assets/`) compares as
/// itself; the part that isn't made yet is added as it's written.
fn whole(path: &Path) -> PathBuf {
    let path = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let mut plain = PathBuf::new();
    for part in path.components() {
        match part {
            Component::ParentDir => {
                plain.pop();
            }
            Component::CurDir => {}
            other => plain.push(other),
        }
    }
    let mut existing = plain.clone();
    let mut rest = Vec::new();
    while !existing.exists() {
        match existing.file_name() {
            Some(name) => rest.push(name.to_os_string()),
            None => return plain,
        }
        existing.pop();
    }
    let Ok(real) = std::fs::canonicalize(&existing) else { return plain };
    let mut out = without_verbatim(real);
    out.extend(rest.into_iter().rev());
    out
}

/// A path as Windows' `canonicalize` gives it (`\\?\D:\...`, `\\?\UNC\server\...`)
/// as it's written elsewhere (`D:\...`, `\\server\...`).
fn without_verbatim(path: PathBuf) -> PathBuf {
    let text = path.to_string_lossy();
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        return PathBuf::from(format!(r"\\{rest}"));
    }
    match text.strip_prefix(r"\\?\") {
        Some(rest) => PathBuf::from(rest),
        None => path,
    }
}

/// Whether `inside` is `folder` or in it, any case (Windows' names are).
fn is_within(inside: &Path, folder: &Path) -> bool {
    let lower = |p: &Path| p.to_string_lossy().replace('\\', "/").trim_end_matches('/').to_lowercase();
    let (inside, folder) = (lower(inside), lower(folder));
    inside == folder || inside.starts_with(&format!("{folder}/"))
}

/// Whether `folder` is an export's (its [`EXPORT_MARKER`] in it, nothing of a project
/// being worked on) or empty: one an export may clear or replace.
fn is_ours(folder: &Path) -> bool {
    let empty = std::fs::read_dir(folder).is_ok_and(|mut entries| entries.next().is_none());
    empty
        || (folder.join(EXPORT_MARKER).is_file()
            && !folder.join("CMakeLists.txt").exists()
            && !folder.join(".editor").exists())
}

/// Why an export can't use `place` (the game's folder, or one it's made in or moved
/// to) for the project in `project`: it's the project's folder or holds it, or is in
/// its `assets/` or `Binaries/`; or it's there and isn't an export's.
fn check_place(place: &Path, project: &Path) -> Result<(), String> {
    let (whole_place, whole_project) = (whole(place), whole(project));
    if is_within(&whole_project, &whole_place) {
        return Err(format!("{} is the game's own folder, or holds it: choose another folder to export into", place.display()));
    }
    for inner in [ASSET_DIR, BINARIES_DIR] {
        if is_within(&whole_place, &whole(&project.join(inner))) {
            return Err(format!("{} is in the game's {inner} folder: choose a folder outside it", place.display()));
        }
    }
    if place.exists() && !(place.is_dir() && is_ours(place)) {
        return Err(format!(
            "{} already has files that aren't an exported game: choose another folder, or empty that one",
            place.display()
        ));
    }
    Ok(())
}

/// Clears `place` if it's there: one [`check_place`] passed.
fn clear(place: &Path) -> Result<(), String> {
    match place.exists() {
        true => std::fs::remove_dir_all(place).map_err(|e| format!("Couldn't clear {} (left from an earlier export): {e}", place.display())),
        false => Ok(()),
    }
}

/// What an export is made of, once it's known it can be made.
struct Prepared {
    project: PathBuf,
    program_name: String,
    folder: PathBuf,
    making: PathBuf,
    replaced: PathBuf,
    plan: ExportFiles,
    /// The game's name, version and icon, for its program's Windows details.
    details: program_details::ProgramDetails,
}

/// The project, its folders checked ([`check_place`]) and its files listed.
fn prepare(export: &ExportGame) -> Result<Prepared, String> {
    let project = crate::project::find_project(&export.project)?;
    let settings = ProjectSettings::load(&project.join(PROJECT_FILE));
    // As `ProjectSettings::name` gives it, of this project's folder.
    let game = match settings.description.name.trim() {
        "" => project.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
        name => name.to_owned(),
    };
    let name = exported_name(&game);
    let program_name = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    let details = program_details::ProgramDetails::of_project(&settings, &project.join(ASSET_DIR), &game, &program_name)?;
    let into = whole(&export.into);
    let folder = into.join(&name);
    let making = into.join(format!("{name}{EXPORTING_SUFFIX}"));
    let replaced = into.join(format!("{name}{REPLACED_SUFFIX}"));
    for place in [&folder, &making, &replaced] {
        check_place(place, &project)?;
    }
    let plan = files_to_export(&project, &settings, &export.class_defaults)?;
    Ok(Prepared { project, program_name, folder, making, replaced, plan, details })
}

/// [`export_game`] of the `kind` with `program` as the game's, without asking it
/// which engine it's made from; `binaries`: another build of the game's C++ over its
/// `Binaries/`; `navigation`: the levels' navigation meshes built again, over those
/// in its `assets/`.
fn copy_game(
    export: &ExportGame,
    kind: BuildKind,
    program: &Path,
    binaries: Option<&Path>,
    navigation: Option<&Path>,
    progress: &mut dyn FnMut(ExportEvent),
) -> Result<ExportReport, String> {
    let Prepared { program_name, folder, making, replaced, plan, details, .. } = prepare(export)?;
    let plan = match binaries {
        Some(binaries) => plan.with_binaries_from(binaries)?,
        None => plan,
    };
    let plan = match navigation.filter(|folder| folder.is_dir()) {
        Some(navigation) => plan.with_assets_from(navigation)?,
        None => plan,
    };
    progress(ExportEvent::Copying { files: plan.files.len() + 1 });
    clear(&making)?;
    clear(&replaced)?;
    // The game's icon and Windows details written into its program once it's copied,
    // and what was left out beside it.
    let list = left_out_list(&plan.left_out, &plan.not_found);
    let made = copy_files(program, &program_name, &plan, &making, progress)
        .and_then(|made| details.write_into(&making.join(&program_name)).map(|()| made))
        .and_then(|made| {
            let file = making.join(LEFT_OUT_FILE);
            std::fs::write(&file, list).map_err(|e| format!("Couldn't write {}: {e}", file.display())).map(|()| made)
        });
    let (files, bytes) = match made {
        Ok(made) => made,
        Err(why) => {
            let _ = std::fs::remove_dir_all(&making);
            return Err(why);
        }
    };
    // The earlier export aside, the new one in its place, then the earlier one gone:
    // a step that fails leaves the earlier one where it was.
    let replacing = folder.exists();
    if replacing {
        if let Err(e) = std::fs::rename(&folder, &replaced) {
            let _ = std::fs::remove_dir_all(&making);
            return Err(format!(
                "Couldn't move the earlier export in {} aside (is the game running from there?): {e}. It's as it was",
                folder.display()
            ));
        }
    }
    if let Err(e) = std::fs::rename(&making, &folder) {
        let _ = std::fs::remove_dir_all(&making);
        let back = replacing && std::fs::rename(&replaced, &folder).is_ok();
        let earlier = match (replacing, back) {
            (false, _) => String::new(),
            (true, true) => ". The earlier export is as it was".into(),
            (true, false) => format!(". The earlier export is in {}", replaced.display()),
        };
        return Err(format!("Couldn't put the export in {}: {e}{earlier}", folder.display()));
    }
    // Left behind if it can't go now (a file of it still open): the next export clears it.
    let _ = clear(&replaced);
    let ExportFiles { levels, left_out, not_found, .. } = plan;
    Ok(ExportReport { program: folder.join(&program_name), folder, files, bytes, levels, build: kind, left_out, not_found })
}

/// Copies the program and `plan`'s files into `making`, after its [`EXPORT_MARKER`]:
/// how many (the program's included, not the marker) and their bytes.
fn copy_files(
    program: &Path,
    program_name: &str,
    plan: &ExportFiles,
    making: &Path,
    progress: &mut dyn FnMut(ExportEvent),
) -> Result<(usize, u64), String> {
    std::fs::create_dir_all(making).map_err(|e| format!("Couldn't make {}: {e}", making.display()))?;
    let marker = format!(
        "Exported by {}: the game's own files, which Export Game replaces whole when it exports the game here again.\n",
        crate::standalone::engine_version()
    );
    std::fs::write(making.join(EXPORT_MARKER), marker).map_err(|e| format!("Couldn't write in {}: {e}", making.display()))?;
    let of = plan.files.len() + 1;
    let all = std::iter::once((program.to_path_buf(), program_name.to_string())).chain(plan.files.iter().cloned());
    let mut bytes = 0;
    for (done, (from, place)) in all.enumerate() {
        let to = making.join(&place);
        if let Some(dir) = to.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("Couldn't make {}: {e}", dir.display()))?;
        }
        bytes += std::fs::copy(&from, &to).map_err(|e| format!("Couldn't copy {} to {}: {e}", from.display(), to.display()))?;
        progress(ExportEvent::Copied { files: done + 1, of, bytes });
    }
    Ok((of, bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A project in the system's temp folder: its settings, two levels with their
    /// side files, a model the Hall has, a hidden file, its C++ built with a
    /// debugger's file, and what only the editor and the build use.
    fn project(name: &str, settings: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nos_export_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let game = dir.join("Game");
        for (file, text) in [
            ("project.ron", settings),
            ("assets/levels/Menu.level.ron", "(name: \"Menu\", objects: [])"),
            ("assets/levels/Menu.navmesh", "mesh"),
            ("assets/levels/Hall.level.ron", HALL),
            ("assets/levels/Hall.lightmaps", "light"),
            ("assets/levels/Hall.navmesh", "mesh"),
            ("assets/Meshes/chair.glb", "model"),
            ("assets/videos/.gitkeep", ""),
            ("Binaries/Game.dll", "library"),
            ("Binaries/Game.pdb", "debugger"),
            ("Binaries/fmod.dll", "theirs"),
            ("CMakeLists.txt", "cmake"),
            ("src/Door.cpp", "code"),
            (".editor/last_level", "levels/Hall.level.ron"),
            ("build/Game.sln", "build"),
        ] {
            let file = game.join(file);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, text).unwrap();
        }
        std::fs::write(dir.join("nos_game.exe"), "the program").unwrap();
        dir
    }

    /// [`copy_game`] with the export's own program, its `Binaries/` as they are.
    fn copy(export: &ExportGame, progress: &mut dyn FnMut(ExportEvent)) -> Result<ExportReport, String> {
        copy_game(export, BuildKind::Development, &export.program, None, None, progress)
    }

    /// No engine's source: only the Development kind can be made.
    fn no_engine(dir: &Path) -> EngineSource {
        EngineSource { folder: dir.join("no engine"), target: dir.join("no engine/target") }
    }

    fn places(files: &ExportFiles) -> Vec<&str> {
        files.files.iter().map(|(_, place)| place.as_str()).collect()
    }

    const MENU_FIRST: &str = "(description: (name: \"The Flat\"), levels: (start_level: \"levels/Menu.level.ron\"))";

    /// A level with a chair.
    const HALL: &str = "(name: \"Hall\", objects: [(name: \"Chair\", transform: (translation: (0.0, 0.0, 0.0), \
                        rotation: (0.0, 0.0, 0.0, 1.0), scale: (1.0, 1.0, 1.0)), kind: Model(path: \"Meshes/chair.glb\"))])";

    #[test]
    fn every_level_and_asset_and_the_library_go_in_but_not_what_only_the_editor_and_build_use() {
        let dir = project("all", MENU_FIRST);
        let settings = ProjectSettings::load(&dir.join("Game/project.ron"));
        let files = files_to_export(&dir.join("Game"), &settings, &[]).unwrap();
        assert_eq!(
            places(&files),
            [
                "project.ron",
                "assets/Meshes/chair.glb",
                "assets/levels/Hall.level.ron",
                "assets/levels/Hall.lightmaps",
                "assets/levels/Hall.navmesh",
                "assets/levels/Menu.level.ron",
                "assets/levels/Menu.navmesh",
                "Binaries/Game.dll",
                "Binaries/fmod.dll",
            ],
            "no .gitkeep, .pdb, sources, build files or .editor"
        );
        assert_eq!(files.levels, ["levels/Hall.level.ron", "levels/Menu.level.ron"]);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The game's surface types go in beside its settings, where it has them.
    #[test]
    fn the_surface_types_go_in_beside_the_settings() {
        let dir = project("surfaces", MENU_FIRST);
        let settings = ProjectSettings::load(&dir.join("Game/project.ron"));
        let places_of = || places(&files_to_export(&dir.join("Game"), &settings, &[]).unwrap()).iter().map(|p| p.to_string()).collect::<Vec<_>>();
        assert!(!places_of().iter().any(|p| p == SURFACE_TYPES_FILE), "none without the file");
        std::fs::write(dir.join("Game").join(SURFACE_TYPES_FILE), "(names: [\"Wood\"])").unwrap();
        assert_eq!(places_of()[..2], ["project.ron", SURFACE_TYPES_FILE]);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn only_the_levels_chosen_go_in_with_their_files_and_the_start_level_always() {
        let dir = project("chosen", MENU_FIRST);
        let mut settings = ProjectSettings::load(&dir.join("Game/project.ron"));
        settings.export.levels = vec!["levels/Menu.level.ron".into()];
        let files = files_to_export(&dir.join("Game"), &settings, &[]).unwrap();
        assert_eq!(files.levels, ["levels/Menu.level.ron"]);
        assert!(!places(&files).iter().any(|p| p.contains("Hall")), "nor the left-out level's mesh and lightmaps: {:?}", places(&files));
        assert!(places(&files).contains(&"assets/levels/Menu.navmesh"));

        // The start level is in even when it isn't listed.
        settings.export.levels = vec!["levels/Hall.level.ron".into()];
        let files = files_to_export(&dir.join("Game"), &settings, &[]).unwrap();
        assert_eq!(files.levels, ["levels/Hall.level.ron", "levels/Menu.level.ron"]);

        settings.export.levels = vec!["levels/Gone.level.ron".into()];
        let why = files_to_export(&dir.join("Game"), &settings, &[]).unwrap_err();
        assert!(why.contains("levels/Gone.level.ron") && why.contains("Levels to Export"), "{why}");
        settings.export.levels.clear();
        settings.levels.start_level.clear();
        let why = files_to_export(&dir.join("Game"), &settings, &[]).unwrap_err();
        assert!(why.contains("no start level"), "{why}");
        settings.levels.start_level = "levels/Gone.level.ron".into();
        assert!(files_to_export(&dir.join("Game"), &settings, &[]).unwrap_err().contains("isn't in the game's assets"));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A game's files for [`only_what_the_game_uses_goes_in_and_what_is_left_out_is_listed`]:
    /// what its levels, settings, data, classes and Always Export name, and what
    /// those name, and some files nothing names.
    fn used_project(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nos_export_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let settings = "(levels: (start_level: \"levels/Menu.level.ron\"), description: (icon: \"icon.png\"), \
                        export: (levels: [\"levels/Menu.level.ron\"], always_export: [\"Voice\", \"Gone\", \"Voice/hello.wav\"]))";
        let menu = r#"(name: "Menu", objects: [(name: "Door", kind: Model(path: "Meshes/door.glb#Scene0"),
            actor: Some((class: "Door", fields: {"open_sound": "sounds\\doors", "look": "Materials/Wood.material.ron",
            "picture": "Textures/gone.png", "next": "levels/Hall.level.ron", "label": "CAM 1", "effect": "Shaders/Look.wgsl",
            "words": {"row": "Rat", "table": "Data/Enemies.table.ron"}})))])"#;
        let gltf = r#"{"materials": [{"name": "rug.png"}], "buffers": [{"uri": "table.bin"}],
            "images": [{"uri": "../Textures/Table%20Top.png"}, {"uri": "data:image/png;base64,AAAA"}]}"#;
        let shader = "#import \"Shaders/common.wgsl\"::tint\n#import \"Shaders/gone.wgsl\"::x\n\
                      // #import \"Shaders/VHS.wgsl\"::old\n#import bevy_pbr::forward_io";
        for (file, text) in [
            ("project.ron", settings),
            ("assets/levels/Menu.level.ron", menu),
            ("assets/levels/Menu.navmesh", "mesh"),
            ("assets/levels/Hall.level.ron", HALL),
            ("assets/levels/Hall.navmesh", "mesh"),
            ("assets/icon.png", "picture"),
            ("assets/Meshes/door.glb", "a model"),
            ("assets/Meshes/door.glb.import.ron", "(events: [(clip: \"Open\", sound: \"Sounds/creak.wav\")])"),
            ("assets/Meshes/chair.glb", "the Hall's"),
            ("assets/Meshes/table.gltf", gltf),
            ("assets/Meshes/table.bin", "buffer"),
            ("assets/Materials/Wood.material.ron", "(texture: Some(\"Textures/wood.png\"), parent: Some(\"Materials/Base.material.ron\"))"),
            ("assets/Materials/Base.material.ron", "(colour: (1.0, 1.0, 1.0, 1.0))"),
            ("assets/Textures/wood.png", "picture"),
            ("assets/Textures/wood.png.import.ron", "(largest: 64)"),
            ("assets/Textures/Table Top.png", "picture"),
            ("assets/Textures/unused.png", "picture"),
            ("assets/Textures/CREDITS.md", "credits"),
            ("assets/Sounds/CREDITS.md", "credits"),
            ("assets/Sounds/creak.wav", "sound"),
            ("assets/Sounds/Doors/open.wav", "sound"),
            ("assets/Sounds/Doors/Close/close.wav", "sound"),
            ("assets/Items/Key.data.ron", "(kind: \"Item\", fields: {\"picture\": \"Textures/key.png\"})"),
            ("assets/Textures/key.png", "picture"),
            // It names the CSV it's made from, which stays out all the same.
            ("assets/Data/Enemies.table.ron", "(kind: \"Enemy\", source: \"Data/Enemies.csv\", rows: [(name: \"Rat\", fields: {\"picture\": \"Textures/rat.png\"})])"),
            ("assets/Data/Enemies.csv", "Name,picture\nRat,Textures/rat.png"),
            ("assets/Data/Flicker.curve.ron", "(kind: Number, channels: [(keys: [(time: 0.0, value: 1.0)])])"),
            ("assets/Textures/rat.png", "picture"),
            ("assets/Voice/hello.wav", "sound"),
            ("assets/Voice/Takes/take_1.wav", "sound"),
            ("assets/Shaders/VHS.wgsl", "shader"),
            ("assets/Shaders/Look.wgsl", shader),
            ("assets/Shaders/common.wgsl", "fn tint() {}"),
            ("assets/Unused/CREDITS.md", "credits"),
            ("assets/Unused/rock.glb", "model"),
        ] {
            let file = dir.join("Game").join(file);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, text).unwrap();
        }
        dir
    }

    #[test]
    fn only_what_the_game_uses_goes_in_and_what_is_left_out_is_listed() {
        let dir = used_project("used");
        let settings = ProjectSettings::load(&dir.join("Game/project.ron"));
        assert_eq!(settings.export.always_export, ["Voice", "Gone", "Voice/hello.wav"]);
        let classes = ["Meshes/table.gltf".to_string(), "CAM 2".into(), "Sounds/missing.ogg".into()];
        let files = files_to_export(&dir.join("Game"), &settings, &classes).unwrap();
        let mut taken: Vec<&str> = places(&files).into_iter().filter_map(|place| place.strip_prefix("assets/")).collect();
        taken.sort_unstable();
        assert_eq!(
            taken,
            [
                "Data/Enemies.table.ron",      // every data table (found by name at run time), as a row field's
                "Data/Flicker.curve.ron",      // every curve, found by name too
                "Items/Key.data.ron",          // every data asset: found by name at run time
                "Materials/Base.material.ron", // the parent of
                "Materials/Wood.material.ron", // what the level's class field names
                "Meshes/door.glb",             // the level's model, without its part's name
                "Meshes/door.glb.import.ron",  // with its import settings
                "Meshes/table.bin",            // what the model a class names by default names
                "Meshes/table.gltf",
                "Shaders/Look.wgsl",   // a class field names it
                "Shaders/common.wgsl", // it imports this, from `assets/`
                "Sounds/CREDITS.md", // the credits of what's used in its folder
                "Sounds/Doors/open.wav", // a folder of sounds named in another case, not its folders
                "Sounds/creak.wav",  // named by the model's import settings
                "Textures/CREDITS.md",
                "Textures/Table Top.png", // from the model's folder, %20 a space
                "Textures/key.png",       // named by a data asset
                "Textures/rat.png",       // named by a data table's row
                "Textures/wood.png",      // the material's
                "Textures/wood.png.import.ron",
                "Voice/Takes/take_1.wav", // Always Export: a folder, with those in it
                "Voice/hello.wav",
                "icon.png", // named by the project's settings
                "levels/Menu.level.ron",
                "levels/Menu.navmesh",
            ]
        );
        assert_eq!(files.levels, ["levels/Menu.level.ron"]);
        let left: Vec<(&str, &str)> = files.left_out.iter().map(|one| (one.place.as_str(), one.why.as_str())).collect();
        let nothing = "nothing exported names it";
        assert_eq!(
            left,
            [
                ("Data/Enemies.csv", nothing), // what the table was made from
                ("Meshes/chair.glb", nothing),
                ("Shaders/VHS.wgsl", nothing),
                ("Sounds/Doors/Close/close.wav", nothing),
                ("Textures/unused.png", nothing),
                ("Unused/CREDITS.md", nothing),
                ("Unused/rock.glb", nothing),
                ("levels/Hall.level.ron", "not in Project Settings > Export > Levels to Export, though levels/Menu.level.ron names it"),
                ("levels/Hall.navmesh", "its level, levels/Hall.level.ron, isn't exported"),
            ]
        );
        let named: Vec<&LeftOut> = files.left_out.iter().filter(|one| !one.named_by.is_empty()).collect();
        assert_eq!(named.len(), 1, "only the level something exported names");
        assert_eq!((named[0].place.as_str(), named[0].named_by.as_slice()), ("levels/Hall.level.ron", &["levels/Menu.level.ron".to_string()][..]));
        let not_found: Vec<(&str, &str)> = files.not_found.iter().map(|one| (one.name.as_str(), one.by.as_str())).collect();
        assert_eq!(
            not_found,
            [
                ("Sounds/missing.ogg", "a class's default"),
                ("Gone", ALWAYS_EXPORT),
                ("Textures/gone.png", "levels/Menu.level.ron"),
                ("Shaders/gone.wgsl", "Shaders/Look.wgsl"),
            ],
            "nor a material's name in a model, nor what a shader's comment says"
        );

        let list = left_out_list(&files.left_out, &files.not_found);
        assert!(list.contains("\n  Shaders/VHS.wgsl: nothing exported names it\n"), "{list}");
        assert!(list.contains("\n  Textures/gone.png: named by levels/Menu.level.ron\n"), "{list}");

        // Every level when none is listed: the Hall, its mesh and its chair go in too.
        let mut every = settings.clone();
        every.export.levels.clear();
        let files = files_to_export(&dir.join("Game"), &every, &classes).unwrap();
        for place in ["assets/levels/Hall.level.ron", "assets/levels/Hall.navmesh", "assets/Meshes/chair.glb"] {
            assert!(places(&files).contains(&place), "{place}");
        }
        // Without the class's default, its model and what it names stay out.
        let files = files_to_export(&dir.join("Game"), &every, &[]).unwrap();
        assert!(!places(&files).iter().any(|place| place.contains("Meshes/table")), "{:?}", places(&files));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A class that names files by default, as game code would write one.
    #[derive(bevy::prelude::Component, Serialize, Deserialize, crate::actor::ClassFields)]
    #[serde(default)]
    struct Radio {
        song: String,
        playlist: Vec<String>,
        volume: f32,
        label: String,
    }

    impl Default for Radio {
        fn default() -> Self {
            Self { song: "Sounds/song.wav".into(), playlist: vec!["Sounds/Music".into(), "".into()], volume: 1.0, label: String::new() }
        }
    }

    impl crate::actor::Actor for Radio {}

    #[test]
    fn the_texts_classes_hold_by_default_are_followed() {
        use crate::actor::ActorAppExt;
        let mut app = bevy::prelude::App::new();
        app.add_actor::<Radio>();
        let texts = class_defaults(app.world().get_resource::<ActorRegistry>(), None);
        assert_eq!(texts, ["Sounds/Music", "Sounds/song.wav"], "each text once, none empty, in lists too");
        assert!(class_defaults(None, None).is_empty());
    }

    #[test]
    fn the_export_is_a_folder_named_after_the_game_with_its_program_renamed() {
        let dir = project("made", MENU_FIRST);
        let export = ExportGame { project: dir.join("Game"), program: dir.join("nos_game.exe"), into: dir.join("Out"), build: BuildKind::Development, engine: no_engine(&dir), class_defaults: vec![] };
        let mut said = Vec::new();
        let report = copy(&export, &mut |event| said.push(event)).unwrap();
        let folder = dir.join("Out/The Flat");
        assert_eq!(whole(&report.folder), whole(&folder));
        let program = folder.join(format!("The Flat{}", std::env::consts::EXE_SUFFIX));
        assert_eq!(std::fs::read_to_string(&program).unwrap(), "the program");
        assert_eq!(std::fs::read_to_string(folder.join("assets/levels/Menu.level.ron")).unwrap(), "(name: \"Menu\", objects: [])");
        assert!(folder.join("Binaries/Game.dll").is_file() && !folder.join("Binaries/Game.pdb").exists());
        assert!(!folder.join("src").exists() && !folder.join(".editor").exists() && !folder.join("CMakeLists.txt").exists());
        assert!(folder.join(EXPORT_MARKER).is_file(), "marked as an export");
        let list = std::fs::read_to_string(folder.join(LEFT_OUT_FILE)).unwrap();
        assert!(list.contains("Left out:\n  nothing\n") && list.contains("not in the game's assets:\n  nothing\n"), "{list}");
        assert!(report.left_out.is_empty() && report.not_found.is_empty());
        assert!(!dir.join("Out/The Flat (exporting)").exists(), "made beside, then put in its place");
        assert_eq!(report.files, 10);
        assert_eq!(said.first(), Some(&ExportEvent::Copying { files: 10 }));
        assert_eq!(said.last(), Some(&ExportEvent::Copied { files: 10, of: 10, bytes: report.bytes }));

        // Again: the earlier export is replaced whole, a file only it had gone, and
        // what an earlier one left half made or moved aside is cleared.
        std::fs::write(folder.join("assets/old.png"), "old").unwrap();
        for left in ["Out/The Flat (exporting)", "Out/The Flat (replaced)"] {
            std::fs::create_dir_all(dir.join(left)).unwrap();
            std::fs::write(dir.join(left).join(EXPORT_MARKER), "").unwrap();
        }
        copy(&export, &mut |_| {}).unwrap();
        assert!(!folder.join("assets/old.png").exists() && program.is_file());
        assert!(!dir.join("Out/The Flat (exporting)").exists() && !dir.join("Out/The Flat (replaced)").exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_folder_that_isnt_an_export_or_the_game_itself_is_never_written_over() {
        let dir = project("refused", MENU_FIRST);
        let mut export = ExportGame { project: dir.join("Game"), program: dir.join("nos_game.exe"), into: dir.join("Out"), build: BuildKind::Development, engine: no_engine(&dir), class_defaults: vec![] };
        std::fs::create_dir_all(dir.join("Out/The Flat")).unwrap();
        std::fs::write(dir.join("Out/The Flat/notes.txt"), "mine").unwrap();
        let why = copy(&export, &mut |_| {}).unwrap_err();
        assert!(why.contains("aren't an exported game"), "{why}");
        assert_eq!(std::fs::read_to_string(dir.join("Out/The Flat/notes.txt")).unwrap(), "mine");

        // Nor one with the game's program and settings but not the export's file.
        std::fs::write(dir.join("Out/The Flat/The Flat.exe"), "a program").unwrap();
        std::fs::write(dir.join("Out/The Flat/project.ron"), "()").unwrap();
        assert!(copy(&export, &mut |_| {}).unwrap_err().contains("aren't an exported game"));
        std::fs::remove_dir_all(dir.join("Out/The Flat")).unwrap();

        // Nor a folder of the names it's made in or moved aside to.
        for (name, kept) in [("The Flat (exporting)", "mine too"), ("The Flat (replaced)", "and mine")] {
            std::fs::create_dir_all(dir.join("Out").join(name)).unwrap();
            std::fs::write(dir.join("Out").join(name).join("notes.txt"), kept).unwrap();
            let why = copy(&export, &mut |_| {}).unwrap_err();
            assert!(why.contains(name) && why.contains("aren't an exported game"), "{why}");
            assert_eq!(std::fs::read_to_string(dir.join("Out").join(name).join("notes.txt")).unwrap(), kept);
            std::fs::remove_dir_all(dir.join("Out").join(name)).unwrap();
        }
        assert!(!dir.join("Out/The Flat").exists());

        // A project whose own folder has the name an export is made in.
        std::fs::rename(dir.join("Game"), dir.join("The Flat (exporting)")).unwrap();
        let inside = ExportGame { project: dir.join("The Flat (exporting)"), into: dir.clone(), ..export.clone() };
        let why = copy(&inside, &mut |_| {}).unwrap_err();
        assert!(why.contains("the game's own folder"), "{why}");
        assert!(dir.join("The Flat (exporting)/src/Door.cpp").is_file(), "the project is untouched");
        std::fs::rename(dir.join("The Flat (exporting)"), dir.join("Game")).unwrap();

        // Into its own assets, or a folder whose game-named folder is the project.
        export.into = dir.join("Game/assets/levels");
        assert!(copy(&export, &mut |_| {}).unwrap_err().contains("assets folder"));
        std::fs::write(dir.join("Game/project.ron"), "()").unwrap();
        export.into = dir.clone();
        let why = copy(&export, &mut |_| {}).unwrap_err();
        assert!(why.contains("the game's own folder"), "{why}");
        assert!(dir.join("Game/src/Door.cpp").is_file());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A folder reached through a junction into the game's `assets/` is refused as that
    /// folder is.
    #[cfg(windows)]
    #[test]
    fn a_junction_into_the_games_assets_is_seen_through() {
        let dir = project("junction", MENU_FIRST);
        let (link, assets) = (dir.join("Link"), dir.join("Game").join("assets"));
        let made = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(&link)
            .arg(&assets)
            .stdout(std::process::Stdio::null())
            .status()
            .is_ok_and(|status| status.success());
        assert!(made, "mklink /J needs no rights");
        let export = ExportGame { project: dir.join("Game"), program: dir.join("nos_game.exe"), into: link.join("levels"), build: BuildKind::Development, engine: no_engine(&dir), class_defaults: vec![] };
        let why = copy(&export, &mut |_| {}).unwrap_err();
        assert!(why.contains("assets folder"), "{why}");
        assert!(!assets.join("levels/The Flat").exists());
        // The junction itself goes, not what it leads to.
        std::fs::remove_dir(&link).unwrap();
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_games_icon_and_details_go_into_its_program_and_an_icon_that_cant_be_read_stops_it() {
        let settings = "(description: (name: \"The Flat\", version: \"0.9\", company: \"Night Shift\", icon: \"Icons/flat.png\"), \
                        levels: (start_level: \"levels/Menu.level.ron\"))";
        let dir = project("details", settings);
        // A Windows program (this test's own), so they can be written into it.
        let program = dir.join("nos_game.exe");
        std::fs::copy(std::env::current_exe().unwrap(), &program).unwrap();
        let export = ExportGame { project: dir.join("Game"), program, into: dir.join("Out"), build: BuildKind::Development, engine: no_engine(&dir), class_defaults: vec![] };

        // Not there: said before anything is copied, with where it's chosen.
        let why = copy(&export, &mut |_| {}).unwrap_err();
        assert!(why.contains("Icons/flat.png") && why.contains("Description > Icon"), "{why}");
        assert!(!dir.join("Out").exists());

        std::fs::create_dir_all(dir.join("Game/assets/Icons")).unwrap();
        image::RgbaImage::from_pixel(16, 16, image::Rgba([90, 20, 20, 255])).save(dir.join("Game/assets/Icons/flat.png")).unwrap();
        let report = copy(&export, &mut |_| {}).unwrap();
        let written = std::fs::read(&report.program).unwrap();
        let wide = |text: &str| text.encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<u8>>();
        for text in ["The Flat", "0.9", "Night Shift", "The Flat.exe"] {
            assert!(written.windows(wide(text).len()).any(|w| w == wide(text).as_slice()), "{text} in its details");
        }
        assert!(report.folder.join("assets/Icons/flat.png").is_file(), "the window's icon goes with the game");
        assert_ne!(written, std::fs::read(&export.program).unwrap(), "the engine's own program as it was");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_program_that_isnt_there_or_of_another_engine_stops_it_before_anything_is_copied() {
        let dir = project("program", MENU_FIRST);
        let export = ExportGame { project: dir.join("Game"), program: dir.join("missing.exe"), into: dir.join("Out"), build: BuildKind::Development, engine: no_engine(&dir), class_defaults: vec![] };
        let why = export_game(&export, &mut |_| {}).unwrap_err();
        assert!(why.contains("isn't there") && why.contains("cargo build"), "{why}");
        assert!(!dir.join("Out").exists());
        let mut job = GameExport::start(export);
        let mut events = Vec::new();
        while !job.is_finished() {
            events.extend(job.poll());
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(matches!(events.as_slice(), [ExportEvent::Failed(why)] if why.contains("isn't there")), "{events:?}");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn names_windows_refuses_are_left_out() {
        assert_eq!(exported_name("The Flat"), "The Flat");
        assert_eq!(exported_name("A: B/C?"), "A BC");
        assert_eq!(exported_name(" ..."), "Game");
        assert_eq!(exported_name("Game."), "Game");
    }

    #[test]
    fn the_settings_are_written_only_when_set() {
        assert!(!ProjectSettings::default().to_ron().contains("export"), "older projects keep their file");
        let mut settings = ProjectSettings::default();
        settings.export.levels = vec!["levels/Menu.level.ron".into()];
        let text = settings.to_ron();
        assert!(text.contains("levels/Menu.level.ron"), "{text}");
        assert_eq!(ProjectSettings::from_ron(&text).unwrap(), settings);
        settings.export = ProjectExport { build: BuildKind::Final, ..Default::default() };
        let text = settings.to_ron();
        assert!(text.contains("build: Final"), "{text}");
        assert_eq!(ProjectSettings::from_ron(&text).unwrap().export.build, BuildKind::Final);
        assert_eq!(ProjectSettings::from_ron("(export: (levels: []))").unwrap().export.build, BuildKind::Development, "the first kind");
        assert_eq!(BuildKind::ALL.map(BuildKind::name), ["Development", "Final"]);
    }

    #[test]
    fn another_build_of_the_games_cpp_takes_the_place_of_its_binaries() {
        let dir = project("binaries", MENU_FIRST);
        let release = dir.join("Release");
        for (file, text) in [("Game.dll", "release library"), ("Game.pdb", "debugger"), ("Game.exp", "linker"), ("extra.dll", "new")] {
            std::fs::create_dir_all(&release).unwrap();
            std::fs::write(release.join(file), text).unwrap();
        }
        let settings = ProjectSettings::load(&dir.join("Game/project.ron"));
        let files = files_to_export(&dir.join("Game"), &settings, &[]).unwrap().with_binaries_from(&release).unwrap();
        let binaries: Vec<_> = files.files.iter().filter(|(_, place)| place.starts_with("Binaries/")).collect();
        assert_eq!(
            binaries.iter().map(|(file, place)| (std::fs::read_to_string(file).unwrap(), place.as_str())).collect::<Vec<_>>(),
            [("release library".to_string(), "Binaries/Game.dll"), ("theirs".into(), "Binaries/fmod.dll"), ("new".into(), "Binaries/extra.dll")],
            "the release library in the editor's place, the DLLs the game ships kept, no debugger's or linker's file"
        );
        assert!(files_to_export(&dir.join("Game"), &settings, &[]).unwrap().with_binaries_from(&dir.join("gone")).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The levels' navigation meshes built again take the place of those kept beside
    /// the levels in the export, and are added for a level that has none.
    #[test]
    fn navigation_meshes_built_again_take_the_place_of_those_kept() {
        let dir = project("navigation", MENU_FIRST);
        let built = dir.join("Built");
        for (file, text) in [("levels/Hall.navmesh", "built again"), ("levels/Deep/Cellar.navmesh", "new")] {
            std::fs::create_dir_all(built.join(file).parent().unwrap()).unwrap();
            std::fs::write(built.join(file), text).unwrap();
        }
        let settings = ProjectSettings::load(&dir.join("Game/project.ron"));
        let files = files_to_export(&dir.join("Game"), &settings, &[]).unwrap().with_assets_from(&built).unwrap();
        let read = |place: &str| files.files.iter().find(|(_, p)| p == place).map(|(file, _)| std::fs::read_to_string(file).unwrap());
        assert_eq!(read("assets/levels/Hall.navmesh").as_deref(), Some("built again"));
        assert_eq!(read("assets/levels/Menu.navmesh").as_deref(), Some("mesh"), "the one kept: up to date");
        assert_eq!(read("assets/levels/Deep/Cellar.navmesh").as_deref(), Some("new"));
        assert_eq!(std::fs::read_to_string(dir.join("Game/assets/levels/Hall.navmesh")).unwrap(), "mesh", "the game's own as it was");

        // The game's program builds them, hidden, for the levels with bounds only.
        let levels = vec!["levels/Hall.level.ron".to_string()];
        let step = navigation_step(Path::new("D:/nos_game.exe"), Path::new("D:/Game"), Path::new("C:/temp/nav"), &levels);
        assert_eq!(step.program, Path::new("D:/nos_game.exe"));
        assert_eq!(step.args, ["--project", "D:/Game", "--unattended", "--build-navigation", "C:/temp/nav", "levels/Hall.level.ron"]);
        let env: Vec<_> = step.env_added.iter().map(|(name, value)| (name.as_str(), value.as_str())).collect();
        assert_eq!(env, [("NO_COLOR", "1"), ("RUST_LOG", "error,nos_engine::nav=warn,nos_engine::level=warn")], "only what matters, as the Console shows it");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Navigation builds' folders left in the temp folder (an export stopped) are
    /// deleted by the next export once they're old; nothing else is.
    #[test]
    fn left_navigation_folders_are_cleared_once_old_and_nothing_else() {
        let temp = std::env::temp_dir().join(format!("nos_export_left_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&temp);
        let (left, other, file) = (temp.join(format!("{NAVIGATION_FOLDER_PREFIX}1_2")), temp.join("nos_export_navigationless"), temp.join(format!("{NAVIGATION_FOLDER_PREFIX}file")));
        std::fs::create_dir_all(left.join("levels")).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(&file, "a file").unwrap();
        clear_left_navigation_folders(&temp, LEFT_FOLDER_AGE);
        assert!(left.is_dir(), "not old yet: another editor may be exporting");
        std::thread::sleep(std::time::Duration::from_millis(50));
        clear_left_navigation_folders(&temp, std::time::Duration::from_millis(10));
        assert!(!left.exists(), "old: cleared");
        assert!(other.is_dir() && file.is_file(), "nothing else");
        let _ = std::fs::remove_dir_all(&temp);
    }

    /// A level with Navigation Bounds has its mesh built by the game program beside
    /// the editor, so the Final kind needs it too: said before anything is built.
    #[test]
    fn a_level_with_bounds_needs_the_game_program_and_a_level_that_cant_be_read_stops_it() {
        let dir = project("navigation_program", MENU_FIRST);
        let hall = dir.join("Game/assets/levels/Hall.level.ron");
        let bounds = crate::level::LevelObjectData::new("Bounds", bevy::prelude::Transform::IDENTITY, crate::level::ObjectKind::NavigationBounds(Default::default()));
        crate::level::Level { objects: vec![bounds], ..crate::level::Level::empty("Hall") }.save(&hall).unwrap();
        let export = ExportGame { project: dir.join("Game"), program: dir.join("gone.exe"), into: dir.join("Out"), build: BuildKind::Final, engine: no_engine(&dir), class_defaults: vec![] };
        let mut said = Vec::new();
        let why = export_game(&export, &mut |event| said.push(event)).unwrap_err();
        assert!(why.contains("game program isn't there") && said.is_empty(), "{why} {said:?}");
        std::fs::write(&hall, "not a level").unwrap();
        let why = export_game(&export, &mut |_| {}).unwrap_err();
        assert!(why.contains("levels/Hall.level.ron couldn't be read"), "{why}");
        assert!(!dir.join("Out").exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// An engine's source to build from: a workspace of one small program named as the
    /// game program, answering with this engine's version only when built with
    /// `final`, so the export takes its program only if it was built as the Final kind.
    fn small_engine(dir: &Path) -> EngineSource {
        let engine = dir.join("Engine");
        let main = format!(
            "fn main() {{\n    if std::env::args().any(|a| a == \"--engine-version\") {{\n        println!(\"{{}}\", if cfg!(feature = \"final\") {{ {:?} }} else {{ \"not final\" }});\n    }}\n}}\n",
            crate::standalone::engine_version()
        );
        let cargo = "[workspace]\nmembers = [\"crates/nos_game\"]\nresolver = \"2\"\n";
        let game = "[package]\nname = \"nos_game\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[features]\nfinal = []\nvideo-ffmpeg = []\n";
        for (file, text) in [("Cargo.toml", cargo), ("crates/nos_game/Cargo.toml", game), ("crates/nos_game/src/main.rs", &main)] {
            std::fs::create_dir_all(engine.join(file).parent().unwrap()).unwrap();
            std::fs::write(engine.join(file), text).unwrap();
        }
        EngineSource { target: engine.join("target"), folder: engine }
    }

    /// The Final kind for real, on a small engine (a few seconds: Cargo builds one
    /// small program in release); the game has no C++ to build.
    #[test]
    fn the_final_kind_builds_the_program_with_cargo_and_exports_that_one() {
        // The kind asked for, whatever the project's file says (Development here).
        let dir = project("final", MENU_FIRST);
        std::fs::remove_file(dir.join("Game/CMakeLists.txt")).unwrap();
        let export = ExportGame { project: dir.join("Game"), program: dir.join("nos_game.exe"), into: dir.join("Out"), build: BuildKind::Final, engine: small_engine(&dir), class_defaults: vec![] };
        let mut said = Vec::new();
        let report = export_game(&export, &mut |event| said.push(event)).unwrap_or_else(|why| panic!("{why}"));
        assert_eq!(report.build, BuildKind::Final);
        assert_eq!(said.first(), Some(&ExportEvent::Building("the game's program".into())), "{said:?}");
        assert!(said.iter().any(|e| matches!(e, ExportEvent::BuildSaid(line) if line.contains("Compiling nos_game"))), "{said:?}");
        assert!(!said.contains(&ExportEvent::Building("the game's C++".into())), "no C++ to build");
        // The program built (only it answers so), with the game's details written into
        // it, still running; not the one beside the editor.
        let answer = std::process::Command::new(&report.program).arg("--engine-version").output().unwrap();
        assert_eq!(String::from_utf8_lossy(&answer.stdout).trim(), crate::standalone::engine_version(), "the program built, not the one beside the editor");
        let built = final_build::final_program(&export.engine.target);
        let exported = std::fs::read(&report.program).unwrap();
        assert!(program_details::is_windows_program(&built) == (exported != std::fs::read(&built).unwrap()), "its details written into a Windows program");
        assert!(report.folder.join("Binaries/Game.dll").is_file(), "the game's Binaries/ as they are without C++ to build");

        // A build that fails says why, with what Cargo said, and nothing is made.
        std::fs::write(export.engine.folder.join("crates/nos_game/src/main.rs"), "fn main() { not rust }").unwrap();
        let _ = std::fs::remove_dir_all(dir.join("Out"));
        let why = export_game(&export, &mut |_| {}).unwrap_err();
        assert!(why.starts_with("Cargo couldn't build the game's program") || why.starts_with("cargo couldn't build the game's program"), "{why}");
        assert!(why.contains("error"), "what Cargo said: {why}");
        assert!(!dir.join("Out/The Flat").exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The Final kind says first what would stop the export, before a build that takes
    /// minutes.
    #[test]
    fn the_final_kind_checks_its_folders_before_it_builds() {
        let dir = project("final_first", MENU_FIRST);
        std::fs::create_dir_all(dir.join("Out/The Flat")).unwrap();
        std::fs::write(dir.join("Out/The Flat/notes.txt"), "mine").unwrap();
        let export = ExportGame { project: dir.join("Game"), program: dir.join("nos_game.exe"), into: dir.join("Out"), build: BuildKind::Final, engine: no_engine(&dir), class_defaults: vec![] };
        let mut said = Vec::new();
        let why = export_game(&export, &mut |event| said.push(event)).unwrap_err();
        assert!(why.contains("aren't an exported game") && said.is_empty(), "{why} {said:?}");
        std::fs::remove_dir_all(dir.join("Out")).unwrap();
        let why = export_game(&export, &mut |_| {}).unwrap_err();
        assert!(why.contains("The engine's source isn't in"), "then the engine's source: {why}");
        let _ = std::fs::remove_dir_all(dir);
    }
}
