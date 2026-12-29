//! A game made ready to hand out: its program, settings, assets and C++ copied into
//! a folder of their own, without the editor or what only it uses (the game's C++
//! sources and build files, the editor's own `.editor`). The editor's Export >
//! Export Game. Unreal: Platforms > Package Project (the Automation Tool's
//! BuildCookRun staging a build), its levels chosen in Project Settings > Packaging.
//!
//! What it makes, in the folder chosen: `<Name>/` (the game's name, Project
//! Settings > Description), holding
//! - `<Name>.exe`: the engine's game program (`nos_game`), renamed; it opens the
//!   project beside it;
//! - `project.ron`;
//! - `assets/`: every file of the game's but the levels left out, with their
//!   navigation meshes and lightmaps ([`ProjectExport::levels`]), and hidden files
//!   (`.gitkeep`);
//! - `Binaries/`: the game's C++ library and the DLLs it ships, without what only a
//!   debugger or a linker reads (`.pdb`, `.lib`, `.exp`, `.ilk`);
//! - [`EXPORT_MARKER`], saying it's an export and of which engine.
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
//! What's left for later parts of roadmap item 48: a final kind built without the
//! `profiler` feature, the levels' navigation meshes built again, only the assets the
//! levels use, packed.

use std::{
    path::{Component, Path, PathBuf},
    sync::{
        mpsc::{self, Receiver, TryRecvError},
        Mutex,
    },
};

use serde::{Deserialize, Serialize};

use crate::{
    actor::cpp_game::BINARIES_DIR,
    level::LEVEL_EXTENSION,
    lightmap::level_of_lightmap_file,
    nav::saved::level_of_navigation_file,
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
}

/// What became of an export since it was last asked ([`GameExport::poll`]).
#[derive(Clone, Debug, PartialEq)]
pub enum ExportEvent {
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

/// Makes `export` now, telling `progress` how it goes: the program checked, then
/// the files copied ([`GameExport`] runs it in the background).
pub fn export_game(export: &ExportGame, progress: &mut dyn FnMut(ExportEvent)) -> Result<ExportReport, String> {
    check_program(&export.program).map_err(|why| program_words(&why))?;
    copy_game(export, progress)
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
/// and its place in the export, `/` between folders; and the levels in it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ExportFiles {
    pub files: Vec<(PathBuf, String)>,
    pub levels: Vec<String>,
}

/// What an export of the project in `project`, with these settings, copies (its
/// program aside); why it can't be made, in words: no start level, a level it names
/// missing.
pub fn files_to_export(project: &Path, settings: &ProjectSettings) -> Result<ExportFiles, String> {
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
    let mut files = vec![(project.join(PROJECT_FILE), PROJECT_FILE.to_string())];
    let mut levels = Vec::new();
    for (file, place) in found {
        let (folder, name) = place.rsplit_once('/').map_or(("", place.as_str()), |(f, n)| (f, n));
        let beside = |level: String| if folder.is_empty() { level } else { format!("{folder}/{level}") };
        let level_of = level_of_navigation_file(name).or_else(|| level_of_lightmap_file(name)).map(beside);
        if name.ends_with(&format!(".{LEVEL_EXTENSION}")) {
            if !kept(&place) {
                continue;
            }
            levels.push(place.clone());
        } else if level_of.is_some_and(|level| !kept(&level)) {
            continue;
        }
        files.push((file, format!("{ASSET_DIR}/{place}")));
    }
    let binaries = project.join(BINARIES_DIR);
    if binaries.is_dir() {
        let mut built = Vec::new();
        walk(&binaries, "", &mut built).map_err(|e| format!("{}: {e}", binaries.display()))?;
        let needed = |place: &str| {
            let ending = place.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
            !BUILD_ONLY.contains(&ending.as_str())
        };
        files.extend(built.into_iter().filter(|(_, place)| needed(place)).map(|(file, place)| (file, format!("{BINARIES_DIR}/{place}"))));
    }
    Ok(ExportFiles { files, levels })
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

/// [`export_game`] without asking the program which engine it's made from.
fn copy_game(export: &ExportGame, progress: &mut dyn FnMut(ExportEvent)) -> Result<ExportReport, String> {
    let project = crate::project::find_project(&export.project)?;
    let settings = ProjectSettings::load(&project.join(PROJECT_FILE));
    let name = exported_name(&settings.description.name);
    let name = if settings.description.name.trim().is_empty() {
        exported_name(&project.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default())
    } else {
        name
    };
    let program_name = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    let into = whole(&export.into);
    let folder = into.join(&name);
    let making = into.join(format!("{name}{EXPORTING_SUFFIX}"));
    let replaced = into.join(format!("{name}{REPLACED_SUFFIX}"));
    for place in [&folder, &making, &replaced] {
        check_place(place, &project)?;
    }
    let plan = files_to_export(&project, &settings)?;
    progress(ExportEvent::Copying { files: plan.files.len() + 1 });
    clear(&making)?;
    clear(&replaced)?;
    let made = copy_files(&export.program, &program_name, &plan, &making, progress);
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
    Ok(ExportReport { program: folder.join(&program_name), folder, files, bytes, levels: plan.levels })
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
    /// side files, a model, a hidden file, its C++ built with a debugger's file,
    /// and what only the editor and the build use.
    fn project(name: &str, settings: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nos_export_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let game = dir.join("Game");
        for (file, text) in [
            ("project.ron", settings),
            ("assets/levels/Menu.level.ron", "()"),
            ("assets/levels/Menu.navmesh", "mesh"),
            ("assets/levels/Hall.level.ron", "()"),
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

    fn places(files: &ExportFiles) -> Vec<&str> {
        files.files.iter().map(|(_, place)| place.as_str()).collect()
    }

    const MENU_FIRST: &str = "(description: (name: \"The Flat\"), levels: (start_level: \"levels/Menu.level.ron\"))";

    #[test]
    fn every_level_and_asset_and_the_library_go_in_but_not_what_only_the_editor_and_build_use() {
        let dir = project("all", MENU_FIRST);
        let settings = ProjectSettings::load(&dir.join("Game/project.ron"));
        let files = files_to_export(&dir.join("Game"), &settings).unwrap();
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

    #[test]
    fn only_the_levels_chosen_go_in_with_their_files_and_the_start_level_always() {
        let dir = project("chosen", MENU_FIRST);
        let mut settings = ProjectSettings::load(&dir.join("Game/project.ron"));
        settings.export.levels = vec!["levels/Menu.level.ron".into()];
        let files = files_to_export(&dir.join("Game"), &settings).unwrap();
        assert_eq!(files.levels, ["levels/Menu.level.ron"]);
        assert!(!places(&files).iter().any(|p| p.contains("Hall")), "nor the left-out level's mesh and lightmaps: {:?}", places(&files));
        assert!(places(&files).contains(&"assets/levels/Menu.navmesh"));

        // The start level is in even when it isn't listed.
        settings.export.levels = vec!["levels/Hall.level.ron".into()];
        let files = files_to_export(&dir.join("Game"), &settings).unwrap();
        assert_eq!(files.levels, ["levels/Hall.level.ron", "levels/Menu.level.ron"]);

        settings.export.levels = vec!["levels/Gone.level.ron".into()];
        let why = files_to_export(&dir.join("Game"), &settings).unwrap_err();
        assert!(why.contains("levels/Gone.level.ron") && why.contains("Levels to Export"), "{why}");
        settings.export.levels.clear();
        settings.levels.start_level.clear();
        let why = files_to_export(&dir.join("Game"), &settings).unwrap_err();
        assert!(why.contains("no start level"), "{why}");
        settings.levels.start_level = "levels/Gone.level.ron".into();
        assert!(files_to_export(&dir.join("Game"), &settings).unwrap_err().contains("isn't in the game's assets"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_export_is_a_folder_named_after_the_game_with_its_program_renamed() {
        let dir = project("made", MENU_FIRST);
        let export = ExportGame { project: dir.join("Game"), program: dir.join("nos_game.exe"), into: dir.join("Out") };
        let mut said = Vec::new();
        let report = copy_game(&export, &mut |event| said.push(event)).unwrap();
        let folder = dir.join("Out/The Flat");
        assert_eq!(whole(&report.folder), whole(&folder));
        let program = folder.join(format!("The Flat{}", std::env::consts::EXE_SUFFIX));
        assert_eq!(std::fs::read_to_string(&program).unwrap(), "the program");
        assert_eq!(std::fs::read_to_string(folder.join("assets/levels/Menu.level.ron")).unwrap(), "()");
        assert!(folder.join("Binaries/Game.dll").is_file() && !folder.join("Binaries/Game.pdb").exists());
        assert!(!folder.join("src").exists() && !folder.join(".editor").exists() && !folder.join("CMakeLists.txt").exists());
        assert!(folder.join(EXPORT_MARKER).is_file(), "marked as an export");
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
        copy_game(&export, &mut |_| {}).unwrap();
        assert!(!folder.join("assets/old.png").exists() && program.is_file());
        assert!(!dir.join("Out/The Flat (exporting)").exists() && !dir.join("Out/The Flat (replaced)").exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_folder_that_isnt_an_export_or_the_game_itself_is_never_written_over() {
        let dir = project("refused", MENU_FIRST);
        let mut export = ExportGame { project: dir.join("Game"), program: dir.join("nos_game.exe"), into: dir.join("Out") };
        std::fs::create_dir_all(dir.join("Out/The Flat")).unwrap();
        std::fs::write(dir.join("Out/The Flat/notes.txt"), "mine").unwrap();
        let why = copy_game(&export, &mut |_| {}).unwrap_err();
        assert!(why.contains("aren't an exported game"), "{why}");
        assert_eq!(std::fs::read_to_string(dir.join("Out/The Flat/notes.txt")).unwrap(), "mine");

        // Nor one with the game's program and settings but not the export's file.
        std::fs::write(dir.join("Out/The Flat/The Flat.exe"), "a program").unwrap();
        std::fs::write(dir.join("Out/The Flat/project.ron"), "()").unwrap();
        assert!(copy_game(&export, &mut |_| {}).unwrap_err().contains("aren't an exported game"));
        std::fs::remove_dir_all(dir.join("Out/The Flat")).unwrap();

        // Nor a folder of the names it's made in or moved aside to.
        for (name, kept) in [("The Flat (exporting)", "mine too"), ("The Flat (replaced)", "and mine")] {
            std::fs::create_dir_all(dir.join("Out").join(name)).unwrap();
            std::fs::write(dir.join("Out").join(name).join("notes.txt"), kept).unwrap();
            let why = copy_game(&export, &mut |_| {}).unwrap_err();
            assert!(why.contains(name) && why.contains("aren't an exported game"), "{why}");
            assert_eq!(std::fs::read_to_string(dir.join("Out").join(name).join("notes.txt")).unwrap(), kept);
            std::fs::remove_dir_all(dir.join("Out").join(name)).unwrap();
        }
        assert!(!dir.join("Out/The Flat").exists());

        // A project whose own folder has the name an export is made in.
        std::fs::rename(dir.join("Game"), dir.join("The Flat (exporting)")).unwrap();
        let inside = ExportGame { project: dir.join("The Flat (exporting)"), into: dir.clone(), ..export.clone() };
        let why = copy_game(&inside, &mut |_| {}).unwrap_err();
        assert!(why.contains("the game's own folder"), "{why}");
        assert!(dir.join("The Flat (exporting)/src/Door.cpp").is_file(), "the project is untouched");
        std::fs::rename(dir.join("The Flat (exporting)"), dir.join("Game")).unwrap();

        // Into its own assets, or a folder whose game-named folder is the project.
        export.into = dir.join("Game/assets/levels");
        assert!(copy_game(&export, &mut |_| {}).unwrap_err().contains("assets folder"));
        std::fs::write(dir.join("Game/project.ron"), "()").unwrap();
        export.into = dir.clone();
        let why = copy_game(&export, &mut |_| {}).unwrap_err();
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
        let export = ExportGame { project: dir.join("Game"), program: dir.join("nos_game.exe"), into: link.join("levels") };
        let why = copy_game(&export, &mut |_| {}).unwrap_err();
        assert!(why.contains("assets folder"), "{why}");
        assert!(!assets.join("levels/The Flat").exists());
        // The junction itself goes, not what it leads to.
        std::fs::remove_dir(&link).unwrap();
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_program_that_isnt_there_or_of_another_engine_stops_it_before_anything_is_copied() {
        let dir = project("program", MENU_FIRST);
        let export = ExportGame { project: dir.join("Game"), program: dir.join("missing.exe"), into: dir.join("Out") };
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
    }
}
