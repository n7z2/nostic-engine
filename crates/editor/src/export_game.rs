//! Export > Export Game: the game made into a folder to hand out, without the
//! editor (`nos_engine::export`), from the top bar's Export dropdown, of the kind
//! its Game Build has chosen (Development, or Final: built first, what the build
//! says in the toast and the Console; Unreal's Binary Configuration). As Unreal
//! 5.8's Platforms > Package Project: a folder is chosen in the computer's own
//! window (the last one offered again), the export runs in the background with a
//! pending toast saying how far it is, and a toast says where it went or why it
//! failed. Export > Export Settings... opens Project Settings > Export (Unreal's
//! Packaging Settings...).
//!
//! It exports the files as they're saved: a level or data file with unsaved
//! changes is said in the toast. Never asks for a folder in a run nobody is at;
//! `--export-game FOLDER` exports into that folder (`screenshot`).

use std::{
    path::{Path, PathBuf},
    sync::{mpsc, Mutex},
};

use bevy::prelude::*;
use nos_engine::{
    actor::{ActorRegistry, DataRegistry},
    export::{class_defaults, BuildKind, EngineSource, ExportEvent, ExportGame, ExportReport, GameExport, LEFT_OUT_FILE},
    project::{project_dir, ProjectSettings},
    standalone::game_program,
};

use crate::{
    history::EditorHistory,
    layout::EditorTab,
    project_settings::Section,
    toast::{ToastId, ToastKind, Toasts},
    ui::{editor_dir, EditorState},
};

/// The editor's exports of the game (in [`EditorState`]).
#[derive(Default)]
pub struct GameExports {
    running: Option<Running>,
    /// The computer's window for choosing the folder, while it's open: what it gives.
    choosing: Option<Mutex<mpsc::Receiver<Option<PathBuf>>>>,
}

struct Running {
    job: GameExport,
    toast: ToastId,
    /// What wasn't saved as it started, said as it ends.
    unsaved: Option<String>,
    /// What's being built, in words ("Building the game's program").
    building: String,
}

impl GameExports {
    pub fn is_running(&self) -> bool {
        self.running.is_some()
    }

    /// The computer's window for choosing its folder is open.
    pub fn is_choosing(&self) -> bool {
        self.choosing.is_some()
    }

    /// Starts exporting into `into` with a pending toast; `unsaved`: what of the
    /// level and the data files isn't saved, in words. False if an export runs
    /// already (said in a toast).
    pub fn start(&mut self, export: ExportGame, unsaved: Option<String>, toasts: &mut Toasts) -> bool {
        let kind = export.build;
        if self.is_running() {
            toasts.info("Already exporting the game");
            return false;
        }
        info!("Exporting the game ({}) into {}", kind.name(), export.into.display());
        let toast = toasts.pending(format!("Exporting the game ({})", kind.name()));
        let first = match kind {
            BuildKind::Development => "Asking the game's program which engine it's of",
            BuildKind::Final => "Looking at the game's files and folders",
        };
        toasts.set_sub_text(toast, first);
        self.running = Some(Running { job: GameExport::start(export), toast, unsaved, building: String::new() });
        true
    }

    /// Takes in what the export said, in its toast; when it ends, says how. Gives
    /// its report when it was made.
    pub fn follow(&mut self, toasts: &mut Toasts) -> Option<Result<ExportReport, String>> {
        let running = self.running.as_mut()?;
        let mut ended = None;
        for event in running.job.poll() {
            match event {
                ExportEvent::Building(what) => {
                    running.building = format!("Building {what}");
                    toasts.set_sub_text(running.toast, &running.building);
                }
                ExportEvent::BuildSaid(line) => {
                    info!(target: "export", "{line}");
                    if !line.trim().is_empty() {
                        toasts.set_sub_text(running.toast, format!("{}\n{}", running.building, shortened(line.trim())));
                    }
                }
                ExportEvent::Copying { files } => toasts.set_sub_text(running.toast, format!("Copying {files} files")),
                ExportEvent::Copied { files, of, bytes } => {
                    toasts.set_sub_text(running.toast, format!("{files} of {of} files, {}", size(bytes)));
                }
                ExportEvent::Done(report) => ended = Some(Ok(report)),
                ExportEvent::Failed(why) => ended = Some(Err(why)),
            }
        }
        let ended = ended?;
        let running = self.running.take()?;
        let (kind, text, sub_text) = export_toast(&ended, running.unsaved.as_deref());
        toasts.finish(running.toast, kind, text, sub_text);
        Some(ended)
    }
}

/// A line a build said, cut to fit a toast.
fn shortened(line: &str) -> String {
    const MOST: usize = 90;
    match line.char_indices().nth(MOST) {
        Some((at, _)) => format!("{}...", &line[..at]),
        None => line.to_string(),
    }
}

/// "12.3 MB".
fn size(bytes: u64) -> String {
    let megabytes = bytes as f64 / (1024.0 * 1024.0);
    if megabytes < 0.1 { format!("{} KB", bytes.div_ceil(1024)) } else { format!("{megabytes:.1} MB") }
}

/// What an export's toast says as it ends (Unreal's "Packaging complete!", in our words).
pub fn export_toast(ended: &Result<ExportReport, String>, unsaved: Option<&str>) -> (ToastKind, String, String) {
    match ended {
        Ok(report) => {
            let levels = match report.levels.len() {
                1 => "1 level".to_string(),
                n => format!("{n} levels"),
            };
            let mut said = vec![report.folder.display().to_string(), format!("{} files, {}, {levels}", report.files, size(report.bytes))];
            // A level something names but that isn't exported is said apart: loading it will fail.
            let named = report.left_out.iter().filter(|one| !one.named_by.is_empty()).count();
            match report.left_out.len() - named {
                0 => {}
                1 => said.push(format!("1 asset file nothing uses left out ({LEFT_OUT_FILE})")),
                n => said.push(format!("{n} asset files nothing uses left out ({LEFT_OUT_FILE})")),
            }
            match named {
                0 => {}
                1 => said.push("1 level named isn't in Levels to Export: see the Console".into()),
                n => said.push(format!("{n} levels named aren't in Levels to Export: see the Console")),
            }
            match report.not_found.len() {
                0 => {}
                1 => said.push("1 file named isn't in the game's assets: see the Console".into()),
                n => said.push(format!("{n} files named aren't in the game's assets: see the Console")),
            }
            if let Some(unsaved) = unsaved {
                said.push(format!("{unsaved} as saved: its unsaved changes aren't in it"));
            }
            (ToastKind::Success, format!("Exported the game ({})", report.build.name()), said.join("\n"))
        }
        Err(why) => (ToastKind::Fail, "Couldn't export the game".into(), why.clone()),
    }
}

/// What isn't saved, in words, or none: the level, data files.
fn unsaved_now(world: &World) -> Option<String> {
    let level = world.get_resource::<EditorHistory>().is_some_and(EditorHistory::unsaved);
    let data = world.resource::<EditorState>().data.now().unsaved.len();
    match (level, data) {
        (false, 0) => None,
        (true, 0) => Some("The level is".into()),
        (false, 1) => Some("A data file is".into()),
        (false, _) => Some("Data files are".into()),
        (true, _) => Some("The level and data files are".into()),
    }
}

/// The file the last folder exported into is noted in, in the editor's own files.
fn last_folder_file() -> PathBuf {
    editor_dir().join("last_export")
}

/// The folder exported into last, if it's still there.
fn last_folder(file: &Path) -> Option<PathBuf> {
    let text = std::fs::read_to_string(file).ok()?;
    Some(PathBuf::from(text.trim())).filter(|folder| folder.is_dir())
}

/// Export > Export Game: asks for the folder in the computer's own window, then
/// exports into it ([`export_into`]). Unreal: Platforms > Package Project.
pub fn start_export(world: &mut World) {
    let state = world.resource::<EditorState>();
    if state.exports.is_running() || state.exports.choosing.is_some() {
        world.resource_mut::<EditorState>().toasts.info("Already exporting the game");
        return;
    }
    if cfg!(test) || nos_engine::settings::is_unattended() {
        return;
    }
    #[cfg(windows)]
    {
        use bevy::window::{PrimaryWindow, RawHandleWrapper};
        let editor = world.query_filtered::<&RawHandleWrapper, With<PrimaryWindow>>().single(world).ok().cloned();
        let last = last_folder(&last_folder_file());
        let (send, chosen) = mpsc::channel();
        // On a thread of its own, so the editor goes on behind it.
        std::thread::spawn(move || {
            let mut window = rfd::FileDialog::new().set_title("Export Game: choose the folder to put it in");
            if let Some(editor) = &editor {
                // SAFETY: on Windows a window can belong to one of another thread, and
                // `editor` keeps that one until this is closed.
                window = window.set_parent(&unsafe { editor.get_handle() });
            }
            if let Some(last) = last {
                window = window.set_directory(last);
            }
            let _ = send.send(window.pick_folder());
        });
        world.resource_mut::<EditorState>().exports.choosing = Some(Mutex::new(chosen));
    }
    #[cfg(not(windows))]
    world.resource_mut::<EditorState>().toasts.info("Export Game chooses its folder in Windows' own window");
}

/// Exports the game into `into` in the background, the folder noted for next
/// time; `--export-game` runs it so, without the window.
pub fn export_into(world: &mut World, into: PathBuf) {
    if into.is_dir() {
        let _ = std::fs::create_dir_all(editor_dir());
        let _ = std::fs::write(last_folder_file(), into.display().to_string());
    }
    let unsaved = unsaved_now(world);
    // The kind as the editor has it: what its Game Build shows.
    let build = world.get_resource::<ProjectSettings>().map(|p| p.export.build).unwrap_or_default();
    // What the game's classes name by default goes in too, as the editor has them loaded.
    let class_defaults = class_defaults(world.get_resource::<ActorRegistry>(), world.get_resource::<DataRegistry>());
    let export = ExportGame { project: project_dir(), program: game_program(), into, build, engine: EngineSource::this_engine(), class_defaults };
    let mut state = world.resource_mut::<EditorState>();
    let state = &mut *state;
    state.exports.start(export, unsaved, &mut state.toasts);
}

/// Export > Game Build: the kind of game Export Game makes, saved in the project's
/// settings (Project Settings > Export > Game Build). Unreal: Platforms > Binary
/// Configuration.
pub fn choose_build(world: &mut World, kind: BuildKind) {
    let Some(mut project) = world.get_resource_mut::<ProjectSettings>() else { return };
    project.export.build = kind;
    let saved = project.save(&ProjectSettings::file());
    if let Err(e) = saved {
        world.resource_mut::<EditorState>().toasts.fail(format!("Project Settings not saved: {e}"));
    }
}

/// Export > Export Settings...: Project Settings at its Export section (Unreal's
/// Packaging Settings...).
pub fn open_settings(world: &mut World) {
    let mut state = world.resource_mut::<EditorState>();
    state.open_tab = Some(EditorTab::ProjectSettings);
    state.project_settings_section = Some(Section::Export);
}

/// Each frame: the folder chosen taken in, and the export followed.
pub fn follow_export(world: &mut World) {
    // None while the window is open (or there's none); else what it gave.
    let chosen = world.resource::<EditorState>().exports.choosing.as_ref().and_then(|choosing| match choosing.lock() {
        Ok(chosen) => match chosen.try_recv() {
            Err(mpsc::TryRecvError::Empty) => None,
            Ok(folder) => Some(folder),
            Err(mpsc::TryRecvError::Disconnected) => Some(None),
        },
        Err(_) => Some(None),
    });
    let Some(chosen) = chosen else { return follow(world) };
    world.resource_mut::<EditorState>().exports.choosing = None;
    if let Some(folder) = chosen {
        export_into(world, folder);
    }
}

fn follow(world: &mut World) {
    let mut state = world.resource_mut::<EditorState>();
    if !state.exports.is_running() {
        return;
    }
    let state = &mut *state;
    match state.exports.follow(&mut state.toasts) {
        Some(Ok(report)) => {
            info!(
                "Exported the game into {}: {} files, {} levels, {} asset files left out (listed in {LEFT_OUT_FILE} there); {} starts it",
                report.folder.display(),
                report.files,
                report.levels.len(),
                report.left_out.len(),
                report.program.display()
            );
            for missing in &report.not_found {
                warn!("Exported without {}: {} names it, but it isn't in the game's assets", missing.name, missing.by);
            }
            for level in report.left_out.iter().filter(|one| !one.named_by.is_empty()) {
                warn!(
                    "Exported without the level {}: {} names it, but it isn't in Project Settings > Export > Levels to Export, so loading it will fail",
                    level.place,
                    level.named_by.join(", ")
                );
            }
        }
        Some(Err(why)) => warn!("Couldn't export the game: {why}"),
        None => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_toast_says_where_it_went_and_what_wasnt_saved_or_why_it_failed() {
        let report = ExportReport {
            folder: "D:/Out/Apartment".into(),
            program: "D:/Out/Apartment/Apartment.exe".into(),
            files: 412,
            bytes: 69 * 1024 * 1024,
            levels: vec!["levels/MainMenu.level.ron".into(), "levels/Apartment.level.ron".into()],
            build: BuildKind::Development,
            left_out: vec![],
            not_found: vec![],
        };
        let (kind, text, sub) = export_toast(&Ok(report.clone()), None);
        assert_eq!((kind, text.as_str()), (ToastKind::Success, "Exported the game (Development)"));
        let (_, text, _) = export_toast(&Ok(ExportReport { build: BuildKind::Final, ..report.clone() }), None);
        assert_eq!(text, "Exported the game (Final)");
        assert_eq!(sub, "D:/Out/Apartment\n412 files, 69.0 MB, 2 levels");
        let (_, _, sub) = export_toast(&Ok(ExportReport { levels: vec![], bytes: 2000, ..report.clone() }), Some("The level is"));
        assert!(sub.ends_with("0 levels\nThe level is as saved: its unsaved changes aren't in it") && sub.contains("2 KB"), "{sub}");
        // What was left out, and what's named but not there.
        let left = |place: &str| nos_engine::export::LeftOut { place: place.into(), why: "nothing exported names it".into(), named_by: vec![] };
        let missing = nos_engine::export::NotFound { name: "Textures/gone.png".into(), by: "levels/Hall.level.ron".into() };
        let level = nos_engine::export::LeftOut {
            place: "levels/Cellar.level.ron".into(),
            why: "not in Levels to Export".into(),
            named_by: vec!["levels/Hall.level.ron".into()],
        };
        let left_out = vec![left("a.png"), left("b.wav"), level];
        let (_, _, sub) = export_toast(&Ok(ExportReport { left_out, not_found: vec![missing], ..report }), None);
        let said = "2 levels\n2 asset files nothing uses left out (assets_left_out.txt)\n1 level named isn't in Levels to Export: see the Console\n\
                    1 file named isn't in the game's assets: see the Console";
        assert!(sub.ends_with(said), "{sub}");
        let (kind, text, sub) = export_toast(&Err("no start level".into()), None);
        assert_eq!((kind, text.as_str(), sub.as_str()), (ToastKind::Fail, "Couldn't export the game", "no start level"));
    }

    #[test]
    fn a_long_line_a_build_says_is_cut_to_fit_the_toast() {
        assert_eq!(shortened("   Compiling bevy v0.16.1"), "   Compiling bevy v0.16.1");
        let long = "é".repeat(100);
        assert_eq!(shortened(&long), format!("{}...", "é".repeat(90)));
    }

    #[test]
    fn the_folder_exported_into_last_is_offered_while_its_there() {
        let dir = std::env::temp_dir().join(format!("editor_last_export_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("last_export");
        assert_eq!(last_folder(&file), None);
        std::fs::write(&file, format!("{}\n", dir.display())).unwrap();
        assert_eq!(last_folder(&file), Some(dir.clone()));
        std::fs::write(&file, dir.join("gone").display().to_string()).unwrap();
        assert_eq!(last_folder(&file), None);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn an_export_is_followed_in_its_toast_until_it_ends() {
        let dir = std::env::temp_dir().join(format!("editor_export_follow_{}", std::process::id()));
        let mut toasts = Toasts::default();
        let mut exports = GameExports::default();
        let engine = EngineSource { folder: dir.join("engine"), target: dir.join("engine/target") };
        let export = ExportGame { project: dir.join("none"), program: dir.join("nos_game.exe"), into: dir.join("out"), build: BuildKind::Development, engine, class_defaults: vec![] };
        assert!(exports.start(export.clone(), None, &mut toasts));
        assert!(!exports.start(export, None, &mut toasts), "one at a time");
        let ended = loop {
            if let Some(ended) = exports.follow(&mut toasts) {
                break ended;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        };
        assert!(ended.unwrap_err().contains("isn't there"), "the program is asked about first");
        assert!(!exports.is_running());
    }
}
