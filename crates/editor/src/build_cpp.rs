//! Building the game's C++ from the editor: Build > C++ > Build C++
//! (Ctrl+Alt+F11) and the top bar's Build button, as Unreal's Compile button
//! and Live Coding's compile. CMake runs in the background
//! (`nos_build_tool::BuildJob`), so the editor goes on working; a pending
//! toast shows how long it has run and what it's on (Live Coding's progress
//! toast), Build > C++ > Cancel Build stops it, and a second Build while one
//! runs starts nothing. What it says goes into the log line by line, and its
//! errors, warnings and notes into the **Messages** panel (Unreal's Message
//! Log), each with its file and line: a click opens the file there in Visual
//! Studio or VS Code, else in the system's own program for it.
//!
//! When it succeeds and the library changed, Hot Reload takes over
//! (`nos_engine::actor::hot_reload`): the watcher, held while the build runs
//! so a library half-linked is never looked at, loads it. When it fails, the
//! C++ loaded before stays, with a toast, and Messages opens.
//!
//! As the editor starts, a library that's missing or built for another
//! version of the engine is asked about: "Build it now?" (Unreal asks the
//! same, as its editor starts). Never in a run nobody is at (`--screenshot`,
//! `--ui-screenshot`, `--unattended`), which never builds by itself either;
//! `--build-question` shows the question for a picture, `--build-cpp` runs
//! Build C++ (`screenshot`).

use std::{
    path::{Path, PathBuf},
    time::{Instant, SystemTime},
};

use bevy::prelude::*;
use bevy_egui::{egui, EguiContexts};
use nos_build_tool::{BuildEnd, BuildEvent, BuildJob, BuildMessage, GameBuild, MessageParser, Severity};
use nos_engine::{
    actor::cpp::{CppGameLibraries, CppHotReload},
    project::project_dir,
};

use crate::{
    layout::EditorTab,
    messages_tab::MessagesPage,
    theme::{self, icons},
    toast::{ToastId, ToastKind, Toasts},
    ui::EditorState,
};

/// Whether the game has C++ to build: a CMakeLists.txt in its folder.
pub fn has_cpp(project: &Path) -> bool {
    project.join("CMakeLists.txt").is_file()
}

/// A file's time of change and length: it was built again if these changed.
type Stamp = Option<(SystemTime, u64)>;

fn stamp(file: &Path) -> Stamp {
    std::fs::metadata(file).ok().and_then(|m| Some((m.modified().ok()?, m.len())))
}

/// How a build ended, for the top of Messages.
#[derive(Clone, Debug, PartialEq)]
pub struct LastBuild {
    pub end: BuildEnd,
    pub errors: usize,
    pub warnings: usize,
    pub seconds: f64,
}

/// What a build that ended asks of Hot Reload and the panels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ended {
    /// Built, and a library's file changed: Hot Reload loads it.
    pub changed: bool,
    pub failed: bool,
    /// Hot Reload watched the files before the build held it.
    pub watched: bool,
}

/// The editor's builds of the game's C++ (in [`EditorState`]).
#[derive(Default)]
pub struct CppBuilds {
    running: Option<Running>,
    /// The last build's errors, warnings and notes, in order, each once.
    pub messages: Vec<BuildMessage>,
    /// Every line the last build said.
    pub output: Vec<String>,
    pub last: Option<LastBuild>,
    /// The start-up question, while it's on screen: each library's file name
    /// and what's wrong with it.
    pub question: Vec<(String, String)>,
    /// The game has C++ (a CMakeLists.txt in its folder): looked at as the
    /// editor starts, when its window comes back to the front, and after
    /// New C++ Class ([`note_project_cpp`]), not every frame.
    pub has_cpp: bool,
}

struct Running {
    job: BuildJob,
    parser: MessageParser,
    toast: ToastId,
    started: Instant,
    /// The game's libraries as they were before: built again if they changed.
    before: Vec<(PathBuf, Stamp)>,
    last_line: String,
    watched: bool,
    cancelling: bool,
}

impl CppBuilds {
    pub fn is_running(&self) -> bool {
        self.running.is_some()
    }

    /// Starts `job`, a build of the game in `project` whose libraries are
    /// `libraries`, with a pending toast; `watched`: whether Hot Reload
    /// watched them (it's held meanwhile). False, and nothing started, if a
    /// build runs already (said in a toast).
    pub fn start(&mut self, job: BuildJob, project: &Path, libraries: &[PathBuf], watched: bool, toasts: &mut Toasts) -> bool {
        if self.is_running() {
            toasts.info("Already building the game's C++");
            return false;
        }
        info!("Building the game's C++ in {} ({})", project.display(), nos_build_tool::BUILD_CONFIG);
        self.messages.clear();
        self.output.clear();
        let toast = toasts.pending("Building the game's C++");
        toasts.set_sub_text(toast, progress(0.0, ""));
        self.running = Some(Running {
            job,
            parser: MessageParser::new(project),
            toast,
            started: Instant::now(),
            before: libraries.iter().map(|file| (file.clone(), stamp(file))).collect(),
            last_line: String::new(),
            watched,
            cancelling: false,
        });
        true
    }

    /// Stops the build running (only the programs it started); false if none runs.
    pub fn cancel(&mut self, toasts: &mut Toasts) -> bool {
        let Some(running) = &mut self.running else { return false };
        running.job.cancel();
        running.cancelling = true;
        toasts.set_sub_text(running.toast, "Cancelling...");
        true
    }

    /// Takes in what the build said since the last frame (into the log, the
    /// output, the messages), shows its progress, and if it ended, says how
    /// in its toast and gives what that asks for.
    pub fn follow(&mut self, toasts: &mut Toasts) -> Option<Ended> {
        let running = self.running.as_mut()?;
        let mut end = None;
        for event in running.job.poll() {
            match event {
                BuildEvent::Step(step) => self.output.push(format!("-- CMake: {step}")),
                BuildEvent::Line(line) => {
                    info!(target: "nos_build", "{line}");
                    for message in running.parser.feed(&line) {
                        add_message(&mut self.messages, message);
                    }
                    if !line.trim().is_empty() {
                        running.last_line = line.trim().to_string();
                    }
                    self.output.push(line);
                }
                BuildEvent::Finished(how) => end = Some(how),
            }
        }
        let seconds = running.started.elapsed().as_secs_f64();
        let Some(end) = end else {
            if !running.cancelling {
                toasts.set_sub_text(running.toast, progress(seconds, &running.last_line));
            }
            return None;
        };
        let mut running = self.running.take().expect("running");
        for message in running.parser.finish() {
            add_message(&mut self.messages, message);
        }
        if let BuildEnd::Failed(why) = &end {
            if !self.messages.iter().any(|m| m.severity == Severity::Error) {
                self.messages.push(BuildMessage { severity: Severity::Error, file: None, line: None, column: None, code: String::new(), text: why.clone() });
            }
        }
        let count = |severity| self.messages.iter().filter(|m| m.severity == severity).count();
        let (errors, warnings) = (count(Severity::Error), count(Severity::Warning));
        let changed = matches!(end, BuildEnd::Succeeded) && running.before.iter().any(|(file, was)| stamp(file) != *was);
        let (kind, text, sub_text) = build_toast(&end, errors, warnings, changed, seconds);
        toasts.finish(running.toast, kind, text, sub_text);
        match &end {
            BuildEnd::Succeeded => info!("Built the game's C++ in {seconds:.0} s ({})", plural(warnings, "warning")),
            BuildEnd::Failed(why) => {
                warn!("Building the game's C++ failed: {why} ({}, {})", plural(errors, "error"), plural(warnings, "warning"))
            }
            BuildEnd::Cancelled => info!("Building the game's C++ was cancelled"),
        }
        let failed = matches!(end, BuildEnd::Failed(_));
        self.last = Some(LastBuild { end, errors, warnings, seconds });
        Some(Ended { changed, failed, watched: running.watched })
    }
}

fn add_message(list: &mut Vec<BuildMessage>, message: BuildMessage) {
    if !list.contains(&message) {
        list.push(message);
    }
}

/// The progress line of a build's toast: how long, and what it's on.
fn progress(seconds: f64, last_line: &str) -> String {
    const LONGEST: usize = 60;
    let line: String = if last_line.chars().count() > LONGEST {
        format!("{}...", last_line.chars().take(LONGEST).collect::<String>())
    } else {
        last_line.to_string()
    };
    let now = if line.is_empty() { format!("{seconds:.0} s") } else { format!("{seconds:.0} s · {line}") };
    format!("{now}\n{CANCEL_HINT}")
}

/// Under a build's progress: how to stop it.
const CANCEL_HINT: &str = "Build > Cancel Build stops it";

/// What a build's toast says as it ends (Live Coding's notification, in our words).
pub fn build_toast(end: &BuildEnd, errors: usize, warnings: usize, changed: bool, seconds: f64) -> (ToastKind, String, String) {
    match end {
        BuildEnd::Succeeded => {
            let mut said = vec![if changed {
                format!("Done in {seconds:.0} s: Hot Reload loads it")
            } else {
                "Nothing changed: the C++ loaded is up to date".to_string()
            }];
            if warnings > 0 {
                said.push(format!("{}: see Messages", plural(warnings, "warning")));
            }
            (ToastKind::Success, "Built the game's C++".to_string(), said.join("\n"))
        }
        BuildEnd::Failed(why) => {
            let sub = if errors > 0 {
                format!("{}, {}: see Messages", plural(errors, "error"), plural(warnings, "warning"))
            } else {
                why.clone()
            };
            (ToastKind::Fail, "Build failed: the game's C++ is as it was".to_string(), sub)
        }
        BuildEnd::Cancelled => (ToastKind::Info, "Build cancelled: the game's C++ is as it was".to_string(), String::new()),
    }
}

/// "1 error", "2 errors".
fn plural(n: usize, one: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{n} {one}s") }
}

/// The libraries the game loaded (or tried to), to see if a build changed them.
fn library_files(world: &World) -> Vec<PathBuf> {
    let Some(libraries) = world.get_resource::<CppGameLibraries>() else { return Vec::new() };
    libraries.0.iter().map(|loaded| match loaded {
        Ok(game) => game.file.clone(),
        Err(error) => error.file.clone(),
    }).collect()
}

/// Build > Build C++: builds the game's C++ in the background, unless a build
/// runs already. Unreal: `ILiveCodingModule::Compile`, the Compile button.
pub fn start_build(world: &mut World) {
    let project = project_dir();
    if world.resource::<EditorState>().cpp_build.is_running() {
        world.resource_mut::<EditorState>().toasts.info("Already building the game's C++");
        return;
    }
    if !has_cpp(&project) {
        let why = format!("{} has no CMakeLists.txt", project.display());
        world.resource_mut::<EditorState>().toasts.push(ToastKind::Fail, "No C++ to build", why);
        return;
    }
    let Some(cmake) = nos_build_tool::find_cmake() else {
        let mut state = world.resource_mut::<EditorState>();
        let why = nos_build_tool::no_cmake();
        state.cpp_build.messages = vec![BuildMessage { severity: Severity::Error, file: None, line: None, column: None, code: String::new(), text: why.clone() }];
        state.toasts.push(ToastKind::Fail, "Couldn't build the game's C++", why);
        state.open_tab = Some(EditorTab::Messages);
        state.messages.page = MessagesPage::Build;
        return;
    };
    let build = GameBuild::of_project(&project);
    let libraries = library_files(world);
    // Held while it builds: a library half-linked is never looked at.
    let watched = world.get_resource_mut::<CppHotReload>().is_some_and(|mut hot| std::mem::replace(&mut hot.watch, false));
    let job = BuildJob::start(build.steps(&cmake));
    let mut state = world.resource_mut::<EditorState>();
    let state = &mut *state;
    state.cpp_build.start(job, &project, &libraries, watched, &mut state.toasts);
}

/// Looks whether the game has C++ ([`CppBuilds::has_cpp`]): as the editor
/// starts and when its window comes to the front again (a CMakeLists.txt
/// may have come meanwhile), as the Assets panel looks for new files.
pub fn note_project_cpp(mut focus: EventReader<bevy::window::WindowFocused>, mut state: ResMut<EditorState>, mut looked: Local<bool>) {
    let focused = focus.read().any(|event| event.focused);
    if std::mem::replace(&mut *looked, true) && !focused {
        return;
    }
    let has = has_cpp(&project_dir());
    if state.cpp_build.has_cpp != has {
        state.cpp_build.has_cpp = has;
    }
}

/// Build > Cancel Build.
pub fn cancel_build(world: &mut World) {
    let mut state = world.resource_mut::<EditorState>();
    let state = &mut *state;
    if !state.cpp_build.cancel(&mut state.toasts) {
        state.toasts.info("Nothing is being built");
    }
}

/// Each frame: takes in what the build said; when it ends, hands over to Hot
/// Reload (the watcher again, which loads a library that changed) and opens
/// Messages if it failed.
pub fn follow_build(world: &mut World) {
    let ended = {
        let mut state = world.resource_mut::<EditorState>();
        if !state.cpp_build.is_running() {
            return;
        }
        let state = &mut *state;
        state.cpp_build.follow(&mut state.toasts)
    };
    let Some(ended) = ended else { return };
    if let Some(mut hot) = world.get_resource_mut::<CppHotReload>() {
        hot.watch = ended.watched;
        // Not watched: reloaded all the same.
        if ended.changed && !ended.watched {
            hot.reload_now();
        }
    }
    if ended.failed {
        let mut state = world.resource_mut::<EditorState>();
        state.open_tab = Some(EditorTab::Messages);
        state.messages.page = MessagesPage::Build;
    }
}

// ---------------------------------------------------------------------------
// The question as the editor starts
// ---------------------------------------------------------------------------

/// The libraries that building would mend (missing, or built for another
/// version), each as its file's name and what's wrong.
pub fn needing_build(libraries: &CppGameLibraries) -> Vec<(String, String)> {
    libraries
        .0
        .iter()
        .filter_map(|loaded| loaded.as_ref().err())
        .filter(|error| error.failure.needs_building())
        .map(|error| {
            let name = error.file.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
            let why = match error.failure {
                nos_engine::actor::cpp::CppGameFailure::Missing => "isn't built yet".to_string(),
                _ => "was built for another version of the engine".to_string(),
            };
            (name, why)
        })
        .collect()
}

/// Once, as the editor starts: asks to build the game's C++ if a library is
/// missing or built for another version (Unreal asks as its editor starts).
/// Never in a run nobody is at; `--build-question` asks all the same (for a
/// picture), with "the game's library" if nothing needs building.
pub fn ask_to_build(mut state: ResMut<EditorState>, libraries: Option<Res<CppGameLibraries>>, mut asked: Local<bool>) {
    if std::mem::replace(&mut *asked, true) {
        return;
    }
    let forced = crate::screenshot::args().iter().any(|a| a == "--build-question");
    if (nos_engine::settings::is_unattended() && !forced) || !has_cpp(&project_dir()) {
        return;
    }
    let mut needing = libraries.map(|l| needing_build(&l)).unwrap_or_default();
    if forced && needing.is_empty() {
        needing.push(("the game's library".to_string(), "isn't built yet".to_string()));
    }
    state.cpp_build.question = needing;
}

/// The question: Build or Not now.
pub fn ui_build_question(mut contexts: EguiContexts, mut state: ResMut<EditorState>, mut commands: Commands) {
    if state.cpp_build.question.is_empty() {
        return;
    }
    let Some(ctx) = contexts.try_ctx_mut() else { return };
    let mut answer = None;
    let modal = egui::Modal::new("build_question".into()).show(ctx, |ui| {
        ui.set_width(380.0);
        ui.label(egui::RichText::new("Build the game's C++?").font(theme::bold(15.0)));
        ui.add_space(4.0);
        for (name, why) in &state.cpp_build.question {
            ui.label(format!("{name} {why}."));
        }
        ui.label(egui::RichText::new("Until it's built, its classes aren't there to place or play.").color(theme::TEXT_DIM));
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            if theme::tool_button(ui, "Build", theme::ACCENT_FILL, true).clicked() {
                answer = Some(true);
            }
            if ui.button("Not now").clicked() {
                answer = Some(false);
            }
        });
    });
    if modal.should_close() {
        answer = Some(false);
    }
    if let Some(build) = answer {
        state.cpp_build.question.clear();
        if build {
            commands.queue(start_build);
        }
    }
}

// ---------------------------------------------------------------------------
// Messages
// ---------------------------------------------------------------------------

/// How the last build went, or that one is running: beside the Messages tab's pages.
pub fn build_status(ui: &mut egui::Ui, builds: &CppBuilds) {
    if builds.is_running() {
        ui.add(egui::Spinner::new().size(14.0).color(theme::ACCENT));
        ui.label("Building the game's C++...");
    } else {
        ui.label(egui::RichText::new(summary(builds.last.as_ref())).color(theme::TEXT));
    }
}

/// The Messages tab's C++ Build page (Unreal's Message Log, its compiler
/// messages): the last build's errors, warnings and notes, each with its place;
/// or everything it said (`output`, the Build Output page).
pub fn ui_build_page(ui: &mut egui::Ui, state: &mut EditorState, output: bool) {
    let builds = &state.cpp_build;
    let mut open = None;
    egui::ScrollArea::vertical().auto_shrink([false, false]).stick_to_bottom(output).show(ui, |ui| {
        ui.add_space(2.0);
        if output {
            for line in &builds.output {
                ui.label(egui::RichText::new(line).monospace().size(11.5).color(theme::TEXT_DIM));
            }
        } else if builds.messages.is_empty() {
            let hint = if builds.last.is_some() || builds.is_running() {
                "No errors or warnings."
            } else {
                "Build > Build C++ (or the top bar's Build) lists the compiler's errors and warnings here."
            };
            ui.label(egui::RichText::new(hint).color(theme::TEXT_DIM));
        } else {
            for (i, message) in builds.messages.iter().enumerate() {
                if message_row(ui, i, message) {
                    open = Some(message.clone());
                }
            }
        }
    });
    if let Some(message) = open {
        if let Some(file) = &message.file {
            if let Err(why) = open_in_code_editor(file, message.line, message.column) {
                state.toasts.fail(why);
            }
        }
    }
}

/// The top line of Messages.
pub fn summary(last: Option<&LastBuild>) -> String {
    let Some(last) = last else { return "No build yet".to_string() };
    let counts = format!("{}, {}", plural(last.errors, "error"), plural(last.warnings, "warning"));
    match &last.end {
        BuildEnd::Succeeded => format!("Build C++ succeeded in {:.0} s: {counts}", last.seconds),
        BuildEnd::Failed(_) => format!("Build C++ failed in {:.0} s: {counts}", last.seconds),
        BuildEnd::Cancelled => "Build C++ cancelled".to_string(),
    }
}

/// One message: its icon, its place (a link to the file and line), its code
/// and text. True if its place was clicked.
fn message_row(ui: &mut egui::Ui, index: usize, message: &BuildMessage) -> bool {
    let (icon, colour) = match message.severity {
        Severity::Error => (icons::X_CIRCLE, theme::STOP),
        Severity::Warning => (icons::WARNING, theme::ACCENT),
        Severity::Note => (icons::INFO, theme::TEXT_DIM),
    };
    let indent = if message.severity == Severity::Note { 22.0 } else { 6.0 };
    let mut clicked = false;
    let fill = if index % 2 == 1 { theme::BG_THUMB } else { egui::Color32::TRANSPARENT };
    egui::Frame::new().fill(fill).inner_margin(egui::Margin::symmetric(0, 3)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            ui.add_space(indent);
            ui.label(egui::RichText::new(icon).size(15.0).color(colour));
            let place = message.place();
            if !place.is_empty() {
                // Worked out only while it's hovered.
                let hint = |ui: &mut egui::Ui| {
                    let file = message.file.as_ref().map(|f| f.display().to_string()).unwrap_or_default();
                    ui.label(format!("{file}\nOpen it here in {}", code_editor_name()));
                };
                if ui.link(place).on_hover_ui(hint).clicked() {
                    clicked = true;
                }
            }
            if !message.code.is_empty() {
                ui.label(egui::RichText::new(&message.code).color(theme::TEXT_DIM));
            }
            ui.label(egui::RichText::new(&message.text).color(if message.severity == Severity::Note { theme::TEXT_DIM } else { theme::TEXT }));
        });
    });
    clicked
}

// ---------------------------------------------------------------------------
// Opening a file at a line
// ---------------------------------------------------------------------------

/// What opens a file of the game's code (Unreal: its source code accessor,
/// chosen in Editor Preferences; here the first found).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CodeEditor {
    /// Visual Studio's `devenv.exe`.
    VisualStudio(PathBuf),
    /// VS Code's `Code.exe`.
    VsCode(PathBuf),
    /// The system's own program for the file.
    System,
}

/// The code editor, once it's been looked for ([`code_editor`]).
static FOUND: std::sync::OnceLock<CodeEditor> = std::sync::OnceLock::new();

/// Looks for the code editor in the background (`vswhere` takes a moment),
/// as the editor starts, so nothing waits for it on the UI's thread. Not in
/// a test or a run nobody is at, where nothing is opened.
pub fn find_code_editor_soon() {
    if cfg!(test) || nos_engine::settings::is_unattended() || FOUND.get().is_some() {
        return;
    }
    let _ = std::thread::Builder::new().name("nos code editor".into()).spawn(|| {
        code_editor();
    });
}

/// Visual Studio if it's there, else VS Code, else the system's program;
/// looked for once (it waits for [`find_code_editor_soon`] if that's looking).
pub fn code_editor() -> &'static CodeEditor {
    FOUND.get_or_init(|| {
        if let Some(devenv) = nos_build_tool::find_visual_studio() {
            return CodeEditor::VisualStudio(devenv);
        }
        let installed = ["LOCALAPPDATA", "ProgramFiles"]
            .iter()
            .filter_map(|var| std::env::var_os(var))
            .map(|dir| PathBuf::from(dir).join(r"Programs\Microsoft VS Code\Code.exe"))
            .chain(std::env::var_os("ProgramFiles").map(|dir| PathBuf::from(dir).join(r"Microsoft VS Code\Code.exe")));
        match installed.into_iter().find(|path| path.is_file()) {
            Some(code) => CodeEditor::VsCode(code),
            None => CodeEditor::System,
        }
    })
}

/// What opens the game's code, as it's said: never waits for it to be
/// found ("the code editor" until it is).
pub fn code_editor_name() -> &'static str {
    match FOUND.get() {
        Some(CodeEditor::VisualStudio(_)) => "Visual Studio",
        Some(CodeEditor::VsCode(_)) => "VS Code",
        Some(CodeEditor::System) => "the program the system opens it with",
        None => "the code editor",
    }
}

/// The program and its arguments that open `file` at `line` and `column` in `editor`.
pub fn open_command(editor: &CodeEditor, file: &Path, line: Option<u32>, column: Option<u32>) -> (PathBuf, Vec<String>) {
    let file_text = file.display().to_string();
    match editor {
        // Opened in the Visual Studio running, or a new one; then to the line.
        CodeEditor::VisualStudio(devenv) => {
            let mut args = vec!["/Edit".to_string(), file_text];
            if let Some(line) = line {
                args.extend(["/Command".to_string(), format!("Edit.GoTo {line}")]);
            }
            (devenv.clone(), args)
        }
        CodeEditor::VsCode(code) => {
            let at = match (line, column) {
                (Some(line), Some(column)) => format!("{file_text}:{line}:{column}"),
                (Some(line), None) => format!("{file_text}:{line}"),
                _ => file_text,
            };
            (code.clone(), vec!["--goto".to_string(), at])
        }
        CodeEditor::System => (PathBuf::from("explorer.exe"), vec![file_text]),
    }
}

/// The program and its arguments that open several `files` (a class's `.h`
/// and `.cpp`), or a folder (the game's, its CMakeLists.txt's: Visual Studio
/// and VS Code open it as a project), in `editor`.
pub fn open_files_command(editor: &CodeEditor, files: &[PathBuf]) -> (PathBuf, Vec<String>) {
    let texts = files.iter().map(|f| f.display().to_string());
    match editor {
        // A folder alone: Visual Studio's Open Folder.
        CodeEditor::VisualStudio(devenv) if files.len() == 1 && files[0].is_dir() => (devenv.clone(), texts.collect()),
        CodeEditor::VisualStudio(devenv) => (devenv.clone(), std::iter::once("/Edit".to_string()).chain(texts).collect()),
        CodeEditor::VsCode(code) => (code.clone(), texts.collect()),
        CodeEditor::System => (PathBuf::from("explorer.exe"), texts.take(1).collect()),
    }
}

/// Opens `file` at `line` in the code editor found ([`code_editor`]). Never in
/// a test or a run nobody is at.
pub fn open_in_code_editor(file: &Path, line: Option<u32>, column: Option<u32>) -> Result<(), String> {
    if !file.exists() {
        return Err(format!("{} isn't there", file.display()));
    }
    if cfg!(test) || nos_engine::settings::is_unattended() {
        return Ok(());
    }
    let (program, args) = open_command(code_editor(), file, line, column);
    spawn(&program, &args, &file.display().to_string())
}

/// Opens `files` (or a folder) in the code editor found, together. Never in a
/// test or a run nobody is at. Tools > Open C++ Project, and a new class's files.
pub fn open_files_in_code_editor(files: &[PathBuf]) -> Result<(), String> {
    if let Some(missing) = files.iter().find(|f| !f.exists()) {
        return Err(format!("{} isn't there", missing.display()));
    }
    if files.is_empty() || cfg!(test) || nos_engine::settings::is_unattended() {
        return Ok(());
    }
    let (program, args) = open_files_command(code_editor(), files);
    let what = files.iter().map(|f| f.display().to_string()).collect::<Vec<_>>().join(", ");
    spawn(&program, &args, &what)
}

fn spawn(program: &Path, args: &[String], what: &str) -> Result<(), String> {
    std::process::Command::new(program).args(args).spawn().map(|_| ()).map_err(|e| format!("Couldn't open {what}: {e}"))
}

/// Tools > Open C++ Project: the game's folder (its CMakeLists.txt) in Visual
/// Studio, else VS Code, else the system's file browser. Unreal: Tools >
/// Open Visual Studio.
pub fn open_cpp_project(world: &mut World) {
    let project = project_dir();
    let result = if has_cpp(&project) {
        open_files_in_code_editor(std::slice::from_ref(&project)).map(|()| format!("Opening {} in {}", project.display(), code_editor_name()))
    } else {
        Err(format!("{} has no CMakeLists.txt: the game has no C++ to open", project.display()))
    };
    world.resource_mut::<EditorState>().toasts.result(result);
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use nos_build_tool::BuildStep;
    use nos_engine::actor::cpp::{CppGameError, CppGameFailure};

    use super::*;

    /// A fake build tool: the command prompt running `script`.
    fn fake(script: &str) -> Vec<BuildStep> {
        let cmd = PathBuf::from(std::env::var_os("ComSpec").unwrap_or_else(|| "cmd.exe".into()));
        vec![BuildStep { name: "build the game's C++".into(), program: cmd, args: vec!["/d".into(), "/c".into(), script.into()], ..Default::default() }]
    }

    fn until_ended(builds: &mut CppBuilds, toasts: &mut Toasts) -> Ended {
        let start = Instant::now();
        loop {
            if let Some(ended) = builds.follow(toasts) {
                return ended;
            }
            assert!(start.elapsed() < Duration::from_secs(30), "it ends");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn project() -> PathBuf {
        std::env::temp_dir().join(format!("editor_build_cpp_{}", std::process::id()))
    }

    #[cfg(windows)]
    #[test]
    fn a_build_that_works_says_so_and_hands_over_to_hot_reload() {
        let dir = project().join("works");
        std::fs::create_dir_all(dir.join("Binaries")).unwrap();
        let library = dir.join("Binaries/Game.dll");
        std::fs::write(&library, "old").unwrap();
        let (mut builds, mut toasts) = (CppBuilds::default(), Toasts::default());
        // (Unquoted: the command prompt reads quotes Rust escapes otherwise.)
        assert!(!library.display().to_string().contains(' '), "the temp folder has no spaces");
        let script = format!(
            "echo Building Custom Rule& echo {}\\src\\Lamp.cpp(3,1): warning C4100: 'x': unreferenced parameter& echo new>{}",
            dir.display(),
            library.display()
        );
        assert!(builds.start(BuildJob::start(fake(&script)), &dir, std::slice::from_ref(&library), true, &mut toasts));
        assert!(builds.is_running());
        assert_eq!(toasts.list()[0].kind, ToastKind::Pending);
        let ended = until_ended(&mut builds, &mut toasts);
        assert_eq!(ended, Ended { changed: true, failed: false, watched: true });
        assert_eq!(builds.messages.len(), 1);
        assert_eq!((builds.messages[0].severity, builds.messages[0].place()), (Severity::Warning, "Lamp.cpp(3)".to_string()));
        assert!(builds.output.iter().any(|l| l == "Building Custom Rule"), "{:?}", builds.output);
        let toast = &toasts.list()[0];
        assert_eq!((toast.kind, toast.text.as_str()), (ToastKind::Success, "Built the game's C++"));
        assert!(toast.sub_text.contains("Hot Reload loads it") && toast.sub_text.contains("1 warning: see Messages"), "{}", toast.sub_text);

        // Built again with nothing to do: nothing for Hot Reload.
        assert!(builds.start(BuildJob::start(fake("echo nothing to do")), &dir, &[library], true, &mut toasts));
        assert_eq!(until_ended(&mut builds, &mut toasts).changed, false);
        assert!(builds.messages.is_empty(), "the last build's");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(windows)]
    #[test]
    fn a_failed_build_lists_its_errors_and_keeps_the_code() {
        let dir = project().join("fails");
        let (mut builds, mut toasts) = (CppBuilds::default(), Toasts::default());
        let script = format!("echo {}\\src\\Door.cpp(7,5): error C2065: 'oops': undeclared identifier& exit 1", dir.display());
        builds.start(BuildJob::start(fake(&script)), &dir, &[], true, &mut toasts);
        let ended = until_ended(&mut builds, &mut toasts);
        assert_eq!(ended, Ended { changed: false, failed: true, watched: true });
        assert_eq!(builds.messages[0].file.as_deref(), Some(dir.join(r"src\Door.cpp").as_path()));
        assert_eq!(builds.messages[0].line, Some(7));
        let toast = &toasts.list()[0];
        assert_eq!((toast.kind, toast.text.as_str()), (ToastKind::Fail, "Build failed: the game's C++ is as it was"));
        assert_eq!(toast.sub_text, "1 error, 0 warnings: see Messages");
        let said = summary(builds.last.as_ref());
        assert!(said.starts_with("Build C++ failed in ") && said.ends_with(" s: 1 error, 0 warnings"), "{said}");

        // Failed with nothing the list knows: why is the one error.
        builds.start(BuildJob::start(fake("exit 3")), &dir, &[], true, &mut toasts);
        until_ended(&mut builds, &mut toasts);
        assert_eq!(builds.messages.len(), 1);
        assert_eq!(builds.messages[0].text, "cmd couldn't build the game's C++ (exit code 3)");
    }

    #[cfg(windows)]
    #[test]
    fn a_second_build_while_one_runs_starts_nothing_and_cancel_stops_it() {
        let dir = project().join("twice");
        let (mut builds, mut toasts) = (CppBuilds::default(), Toasts::default());
        assert!(builds.start(BuildJob::start(fake("ping -n 60 127.0.0.1 >nul")), &dir, &[], false, &mut toasts));
        assert!(!builds.start(BuildJob::start(fake("echo second")), &dir, &[], false, &mut toasts), "one at a time");
        assert_eq!(toasts.list().last().unwrap().text, "Already building the game's C++");
        assert_eq!(builds.follow(&mut toasts), None, "still building");
        let asked = Instant::now();
        assert!(builds.cancel(&mut toasts));
        let ended = until_ended(&mut builds, &mut toasts);
        assert!(asked.elapsed() < Duration::from_secs(10), "stopped at once");
        assert_eq!(ended, Ended { changed: false, failed: false, watched: false });
        assert_eq!(builds.last.as_ref().map(|l| &l.end), Some(&BuildEnd::Cancelled));
        assert!(!builds.output.iter().any(|l| l == "second"), "the second never ran");
        assert_eq!(toasts.list()[0].text, "Build cancelled: the game's C++ is as it was");
        assert!(!builds.cancel(&mut toasts), "nothing to cancel");
    }

    #[test]
    fn the_progress_says_how_long_and_what_its_on() {
        assert_eq!(progress(12.4, "Door.cpp"), "12 s · Door.cpp\nBuild > Cancel Build stops it");
        assert_eq!(progress(3.0, ""), "3 s\nBuild > Cancel Build stops it");
        assert!(progress(1.0, &"x".repeat(80)).starts_with(&format!("1 s · {}...\n", "x".repeat(60))));
    }

    #[test]
    fn the_question_at_start_is_only_for_what_building_mends() {
        let error = |file: &str, failure| Err(CppGameError { file: file.into(), failure, message: "why".into() });
        let libraries = CppGameLibraries(vec![
            error("C:/g/Binaries/Gone.dll", CppGameFailure::Missing),
            error("C:/g/Binaries/Old.dll", CppGameFailure::OtherVersion),
            error("C:/g/Binaries/Broken.dll", CppGameFailure::Other),
        ]);
        assert_eq!(
            needing_build(&libraries),
            [
                ("Gone.dll".to_string(), "isn't built yet".to_string()),
                ("Old.dll".to_string(), "was built for another version of the engine".to_string()),
            ]
        );
    }

    #[test]
    fn a_message_opens_at_its_line_in_the_code_editor() {
        let file = Path::new(r"C:\game\src\Door.cpp");
        let devenv = CodeEditor::VisualStudio(r"C:\VS\devenv.exe".into());
        assert_eq!(open_command(&devenv, file, Some(7), Some(5)).1, ["/Edit", r"C:\game\src\Door.cpp", "/Command", "Edit.GoTo 7"]);
        let code = CodeEditor::VsCode(r"C:\Code\Code.exe".into());
        assert_eq!(open_command(&code, file, Some(7), Some(5)).1, ["--goto", r"C:\game\src\Door.cpp:7:5"]);
        assert_eq!(open_command(&code, file, None, None).1, ["--goto", r"C:\game\src\Door.cpp"]);
        assert_eq!(open_command(&CodeEditor::System, file, Some(7), None), ("explorer.exe".into(), vec![r"C:\game\src\Door.cpp".to_string()]));
        // In a test nothing is opened; a file that isn't there is said.
        let here = std::env::current_exe().unwrap();
        assert_eq!(open_in_code_editor(&here, Some(7), None), Ok(()));
        assert!(open_in_code_editor(Path::new(r"C:\nowhere\Door.cpp"), Some(7), None).unwrap_err().ends_with("isn't there"));
    }

    #[test]
    fn a_new_class_and_the_project_open_together_in_the_code_editor() {
        let files = [PathBuf::from(r"C:\game\src\Lamp.h"), PathBuf::from(r"C:\game\src\Lamp.cpp")];
        let devenv = CodeEditor::VisualStudio(r"C:\VS\devenv.exe".into());
        assert_eq!(open_files_command(&devenv, &files).1, ["/Edit", r"C:\game\src\Lamp.h", r"C:\game\src\Lamp.cpp"]);
        let code = CodeEditor::VsCode(r"C:\Code\Code.exe".into());
        assert_eq!(open_files_command(&code, &files).1, [r"C:\game\src\Lamp.h", r"C:\game\src\Lamp.cpp"]);
        // A folder: Visual Studio's Open Folder, VS Code's folder.
        let folder = std::env::temp_dir();
        assert_eq!(open_files_command(&devenv, std::slice::from_ref(&folder)).1, [folder.display().to_string()]);
        assert_eq!(open_files_command(&CodeEditor::System, std::slice::from_ref(&folder)), ("explorer.exe".into(), vec![folder.display().to_string()]));
        assert_eq!(open_files_in_code_editor(std::slice::from_ref(&folder)), Ok(()), "never opened in a test");
        // Never looked for in a test, so never waited for.
        find_code_editor_soon();
        assert_eq!(code_editor_name(), "the code editor");
    }

    #[test]
    fn the_toasts_say_it_in_our_words() {
        let (kind, text, sub) = build_toast(&BuildEnd::Succeeded, 0, 0, false, 2.0);
        assert_eq!((kind, text.as_str(), sub.as_str()), (ToastKind::Success, "Built the game's C++", "Nothing changed: the C++ loaded is up to date"));
        let (_, _, sub) = build_toast(&BuildEnd::Failed("CMake couldn't set up".into()), 0, 0, false, 2.0);
        assert_eq!(sub, "CMake couldn't set up");
        for (_, text, sub) in [build_toast(&BuildEnd::Succeeded, 1, 2, true, 1.0), build_toast(&BuildEnd::Cancelled, 0, 0, false, 1.0)] {
            for word in ["Live Coding", "Unreal", "Compile"] {
                assert!(!text.contains(word) && !sub.contains(word), "our own words (rule 15)");
            }
        }
    }
}
