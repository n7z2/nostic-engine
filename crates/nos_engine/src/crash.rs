//! What a game program does when it crashes: a report of what went wrong written
//! into the player's folder for the game, and a message box saying so, since a game
//! handed out has no console window to say it in (Export Game's Final kind). Unreal:
//! the engine's crash handler around `GuardedMain`, its crash context written into
//! `Saved/Crashes` (`FGenericCrashContext`), and `FPlatformMisc::MessageBoxExt`.
//!
//! * [`install_handler`] first, before the app is made: from then on every panic is
//!   noted (on any thread: where, what it said, the stack with `RUST_BACKTRACE`) and
//!   the log's last lines are kept ([`log_layer`], which the engine's log has).
//!   On Windows the main thread's queue then gets an empty message, so winit passes a
//!   panic of the frame on at once rather than at the window's next message.
//! * [`run_guarded`] runs the app: if it panics, or ends with an error after one of its
//!   threads panicked (Bevy's renderer thread does so), that's a crash: a
//!   [`CrashReport`] is written into the game's [`crash_folder`], said on the program's
//!   error output, and shown in a message box ([`show_error_dialog`]).
//! * The program's own start-up errors (a project that can't be opened) are shown with
//!   [`show_error_dialog`] too.
//!
//! A panic that's caught and dealt with (a light bake's, a navigation mesh's) is noted
//! as well, but makes no report unless the program then ends with an error. A crash of
//! the game's C++ library that isn't a C++ exception (a bad pointer) ends the program
//! without a report.
//! Not part of game code: the engine's game program (`nos_game`) calls these.

use std::{
    any::Any,
    backtrace::{Backtrace, BacktraceStatus},
    collections::VecDeque,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc, Mutex, Once, OnceLock,
    },
    time::{Instant, SystemTime},
};

use bevy::{
    app::AppExit,
    log::{tracing_subscriber::{layer::Context, Layer}, BoxedLayer},
    prelude::App,
};
use tracing::{Event, Level, Subscriber};

use crate::{
    console::log::{category_of, MessageText},
    export::BuildKind,
    project::ProjectSettings,
    settings::{is_unattended, player_folder},
    standalone::engine_version,
};

/// The folder of the crash reports in the player's folder for the game
/// ([`player_folder`]). Unreal: `Saved/Crashes`.
pub const CRASH_FOLDER: &str = "Crashes";

/// How many reports a folder keeps: the oldest go as a new one is written.
pub const KEPT_REPORTS: usize = 10;

/// How many of the log's last lines a report holds.
pub const KEPT_LOG_LINES: usize = 300;

/// How many panics are noted at most, the oldest let go first.
pub const KEPT_PANICS: usize = 16;

/// The exit code of a program that crashed: Rust's own for a panic.
pub const CRASH_EXIT_CODE: u8 = 101;

/// A panic as it was noted: on which thread, where in the source, what it said, and
/// the stack then. Unreal: a crash context's call stack and error message.
#[derive(Clone, Debug)]
pub struct PanicNote {
    /// Counted from 0 since the handler was installed.
    pub number: usize,
    /// The thread's name (`main`, Bevy's `Compute Task Pool (2)`), or "unnamed".
    pub thread: String,
    /// `file:line:column`, if Rust knows it.
    pub place: Option<String>,
    /// What the panic said.
    pub message: String,
    /// The stack where it happened, when `RUST_BACKTRACE` (or `RUST_LIB_BACKTRACE`) asks
    /// for it as for Rust's own panic message: written out, it's looked up in the
    /// program's debug information, which takes minutes with a development build's.
    /// Only addresses in a build without it.
    pub stack: Arc<Backtrace>,
}

static INSTALLED: Once = Once::new();
static STARTED: OnceLock<Instant> = OnceLock::new();
static PANICS_SEEN: AtomicUsize = AtomicUsize::new(0);
static PANICS: Mutex<VecDeque<PanicNote>> = Mutex::new(VecDeque::new());
static LOG_LINES: Mutex<VecDeque<String>> = Mutex::new(VecDeque::new());

/// From now on every panic is noted ([`panics_since`]) before Rust's own hook says it,
/// and the log's last lines are kept ([`log_layer`]). Once is enough; again does
/// nothing. Call it first, before the app is made. Unreal: the crash handler the
/// engine sets as it starts (`FPlatformMisc::SetCrashHandler`).
pub fn install_handler() {
    INSTALLED.call_once(|| {
        let _ = STARTED.set(Instant::now());
        let wake = MainThread::this_one();
        let before = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let place = info.location().map(|at| format!("{}:{}:{}", at.file(), at.line(), at.column()));
            note_panic(panic_text(info.payload()), place);
            before(info);
            wake.wake();
        }));
    });
}

/// The thread that installed the handler, the one the window's events come to.
#[derive(Clone, Copy)]
struct MainThread(#[cfg_attr(not(windows), allow(dead_code))] u32);

#[cfg(windows)]
#[link(name = "user32")]
extern "system" {
    fn MessageBoxW(window: *mut std::ffi::c_void, text: *const u16, caption: *const u16, kind: u32) -> i32;
    fn PostThreadMessageW(thread: u32, message: u32, wparam: usize, lparam: isize) -> i32;
}

#[cfg(windows)]
#[link(name = "kernel32")]
extern "system" {
    fn GetCurrentThreadId() -> u32;
}

impl MainThread {
    #[cfg(windows)]
    fn this_one() -> Self {
        // SAFETY: no arguments, no state.
        Self(unsafe { GetCurrentThreadId() })
    }

    #[cfg(not(windows))]
    fn this_one() -> Self {
        Self(0)
    }

    /// An empty message (`WM_NULL`) for its queue. On Windows, winit keeps a panic of
    /// the app's frame until the next message the window gets and only then passes it
    /// on: a hidden window, or one nobody moves the mouse over, may get none for minutes.
    #[cfg(windows)]
    fn wake(self) {
        // SAFETY: a message with no data; a thread without a queue just refuses it.
        unsafe { PostThreadMessageW(self.0, 0, 0, 0) };
    }

    #[cfg(not(windows))]
    fn wake(self) {}
}

/// Whether [`install_handler`] was called.
pub fn is_installed() -> bool {
    INSTALLED.is_completed()
}

fn note_panic(message: String, place: Option<String>) {
    let number = PANICS_SEEN.fetch_add(1, Ordering::SeqCst);
    let thread = std::thread::current().name().unwrap_or("unnamed").to_owned();
    let note = PanicNote { number, thread, place, message, stack: Arc::new(Backtrace::capture()) };
    keep_newest(&mut PANICS.lock().unwrap_or_else(|poisoned| poisoned.into_inner()), note, KEPT_PANICS);
}

/// How many panics have been noted since [`install_handler`].
pub fn panics_seen() -> usize {
    PANICS_SEEN.load(Ordering::SeqCst)
}

/// The panics noted whose [`number`](PanicNote::number) is `first` or after, oldest
/// first (at most [`KEPT_PANICS`]).
pub fn panics_since(first: usize) -> Vec<PanicNote> {
    let panics = PANICS.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    panics.iter().filter(|note| note.number >= first).cloned().collect()
}

/// What a panic said: its text, or that it said none.
pub fn panic_text(payload: &(dyn Any + Send)) -> String {
    if let Some(text) = payload.downcast_ref::<&str>() {
        (*text).to_owned()
    } else if let Some(text) = payload.downcast_ref::<String>() {
        text.clone()
    } else {
        "(a panic with no message)".to_owned()
    }
}

/// The log's last lines kept for a report, oldest first (at most [`KEPT_LOG_LINES`]).
pub fn recent_log_lines() -> Vec<String> {
    LOG_LINES.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).iter().cloned().collect()
}

/// Keeps a line of the log as a report shows it.
fn keep_log_line(line: String) {
    keep_newest(&mut LOG_LINES.lock().unwrap_or_else(|poisoned| poisoned.into_inner()), line, KEPT_LOG_LINES);
}

/// `item` added to `list` last, the oldest let go of beyond `most`.
fn keep_newest<T>(list: &mut VecDeque<T>, item: T, most: usize) {
    list.push_back(item);
    while list.len() > most {
        list.pop_front();
    }
}

/// For [`bevy::log::LogPlugin::custom_layer`]: the log's last lines kept for a crash
/// report, once [`install_handler`] has been called (none otherwise: the editor's log
/// isn't kept twice). Unreal: the log file a crash report takes with it.
pub fn log_layer(_app: &mut App) -> Option<BoxedLayer> {
    is_installed().then(|| Box::new(RecentLines) as BoxedLayer)
}

struct RecentLines;

impl<S: Subscriber> Layer<S> for RecentLines {
    fn on_event(&self, event: &Event<'_>, _ctx: Context<'_, S>) {
        let metadata = event.metadata();
        if metadata.fields().field("tracy.frame_mark").is_some() {
            return;
        }
        let level = match *metadata.level() {
            Level::ERROR => "error",
            Level::WARN => "warning",
            _ => "info",
        };
        let mut text = MessageText::default();
        event.record(&mut text);
        let seconds = STARTED.get().map_or(0.0, |started| started.elapsed().as_secs_f64());
        keep_log_line(format!("[{seconds:9.3}] {level:<7} {}: {}", category_of(metadata.target()), text.0));
    }
}

/// How a crashed run ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CrashEnd {
    /// A panic came out of the app (on the main thread, or one passed on to it), saying this.
    Panicked(String),
    /// The app ended with this error code after a thread of its own panicked.
    ErrorAfterPanic(u8),
}

/// A crash written down: the game, the engine and build it's of, when, how it ended,
/// the panics of the run and the log's last lines. Unreal: `FGenericCrashContext`
/// (`CrashContext.runtime-xml` and the log in `Saved/Crashes/<crash>`).
#[derive(Clone, Debug)]
pub struct CrashReport {
    /// The game's name (Project Settings > Description).
    pub game: String,
    pub build: BuildKind,
    pub ended: CrashEnd,
    /// Seconds since 1970 (UTC) when it was made.
    pub time: u64,
    /// The run's panics, oldest first.
    pub panics: Vec<PanicNote>,
    /// The log's last lines, oldest first.
    pub log: Vec<String>,
}

impl CrashReport {
    /// A report of this run now: the panics noted since panic number `first` and the
    /// log's last lines.
    pub fn of_this_run(game: &str, build: BuildKind, ended: CrashEnd, first: usize) -> Self {
        let time = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |since| since.as_secs());
        Self { game: game.to_owned(), build, ended, time, panics: panics_since(first), log: recent_log_lines() }
    }

    /// What went wrong in a line: the first panic of the run (where it began), else
    /// how it ended.
    pub fn summary(&self) -> String {
        match (self.panics.first(), &self.ended) {
            (Some(first), _) => first.message.clone(),
            (None, CrashEnd::Panicked(message)) => message.clone(),
            (None, CrashEnd::ErrorAfterPanic(code)) => format!("it ended with error code {code}"),
        }
    }

    /// The report as it's written.
    pub fn text(&self) -> String {
        let mut text = format!("{} stopped because of an error.\n\n", self.game);
        text += &format!("Game: {}\nEngine: {}\nBuild: {}\n", self.game, engine_version(), self.build.name());
        text += &format!("Time: {} UTC\n", utc_time(self.time, " ", ":"));
        text += &format!("System: {} {}\n", std::env::consts::OS, std::env::consts::ARCH);
        text += &format!("Command line: {}\n", std::env::args().collect::<Vec<_>>().join(" "));
        text += &match &self.ended {
            CrashEnd::Panicked(message) => format!("Ended: a panic: {message}\n"),
            CrashEnd::ErrorAfterPanic(code) => format!("Ended: with error code {code}, after a thread panicked\n"),
        };
        text += &format!("\nPanics in this run, oldest first ({}):\n", self.panics.len());
        if self.panics.is_empty() {
            text += "  (none noted)\n";
        }
        for note in &self.panics {
            text += &format!("\nOn thread '{}', at {}:\n{}\n", note.thread, note.place.as_deref().unwrap_or("(unknown place)"), note.message);
            text += &match note.stack.status() {
                BacktraceStatus::Captured => format!("Stack:\n{}\n", note.stack),
                _ => "Stack: not kept (run the game with RUST_BACKTRACE=1 for it)\n".to_owned(),
            };
        }
        text += &format!("\nThe log's last lines ({}):\n", self.log.len());
        for line in &self.log {
            text += line;
            text += "\n";
        }
        text
    }

    /// Writes the report into `folder` (made if needed) as `crash_<date>_<time>.log`
    /// (UTC), another name if that's taken, and lets go of all but the newest
    /// [`KEPT_REPORTS`]. Gives the file.
    pub fn write_into(&self, folder: &Path) -> std::io::Result<PathBuf> {
        std::fs::create_dir_all(folder)?;
        let stamp = utc_time(self.time, "_", "-");
        let mut file = folder.join(format!("crash_{stamp}.log"));
        for again in 2.. {
            if !file.exists() {
                break;
            }
            file = folder.join(format!("crash_{stamp}_{again}.log"));
        }
        std::fs::write(&file, self.text())?;
        forget_old_reports(folder, &file);
        Ok(file)
    }
}

/// All but the newest [`KEPT_REPORTS`] reports in `folder` deleted, never `kept`.
fn forget_old_reports(folder: &Path, kept: &Path) {
    let Ok(entries) = std::fs::read_dir(folder) else { return };
    let mut reports: Vec<(SystemTime, PathBuf)> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.file_name().and_then(|name| name.to_str()).is_some_and(|name| name.starts_with("crash_") && name.ends_with(".log")))
        .map(|path| (path.metadata().and_then(|about| about.modified()).unwrap_or(SystemTime::UNIX_EPOCH), path))
        .collect();
    // Newest first: by when written, then by name (the same second).
    reports.sort_by(|a, b| b.cmp(a));
    for (_, path) in reports.into_iter().skip(KEPT_REPORTS) {
        if path != kept {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// `seconds` since 1970 as `2026-12-29<between>14:03:05` (UTC), the time's parts
/// joined by `colon`.
pub fn utc_time(seconds: u64, between: &str, colon: &str) -> String {
    let days = (seconds / 86_400) as i64;
    let in_day = seconds % 86_400;
    // Days to a date in the Gregorian calendar (H. Hinnant's `civil_from_days`).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let day_of_era = z.rem_euclid(146_097);
    let year_of_era = (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let mp = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    let (hour, minute, second) = (in_day / 3600, in_day / 60 % 60, in_day % 60);
    format!("{year:04}-{month:02}-{day:02}{between}{hour:02}{colon}{minute:02}{colon}{second:02}")
}

/// The game's crash reports' folder: [`CRASH_FOLDER`] in the player's folder for it
/// (`%LOCALAPPDATA%\<project name>\Crashes` on Windows). None if the system gives no
/// folder for its user. Unreal: `%LOCALAPPDATA%\<Project>\Saved\Crashes` for a packaged game.
pub fn crash_folder(project: &ProjectSettings) -> Option<PathBuf> {
    Some(player_folder(project)?.join(CRASH_FOLDER))
}

/// How [`run_guarded`] deals with a crash.
#[derive(Clone, Debug)]
pub struct CrashHandling {
    /// The game's name, for the report and the message box's title.
    pub game: String,
    pub build: BuildKind,
    /// Where the report goes ([`crash_folder`]); none: it's only said.
    pub folder: Option<PathBuf>,
    /// Whether a message box says it (never in an [unattended](is_unattended) run).
    pub dialog: bool,
}

/// Runs the app (`run`: `|| app.run()`) and deals with a crash: a panic out of it, or
/// an error code after a thread of the run panicked. Its report is written into
/// `handling.folder`, said on the error output, and shown in a message box if
/// `handling.dialog`; it ends with [`CRASH_EXIT_CODE`] (a panic) or the app's own code.
/// Anything else is given back as the app ended. Unreal: `GuardedMain`'s crash guard.
pub fn run_guarded(run: impl FnOnce() -> AppExit, handling: &CrashHandling) -> AppExit {
    let first = panics_seen();
    let ended = std::panic::catch_unwind(std::panic::AssertUnwindSafe(run));
    let end = match crash_end(ended, panics_seen() > first) {
        Ok(exit) => return exit,
        Err(end) => end,
    };
    let exit = match end {
        CrashEnd::Panicked(_) => AppExit::from_code(CRASH_EXIT_CODE),
        CrashEnd::ErrorAfterPanic(code) => AppExit::from_code(code),
    };
    let report = CrashReport::of_this_run(&handling.game, handling.build, end, first);
    let written = handling.folder.as_deref().map(|folder| report.write_into(folder).map_err(|why| why.to_string()));
    let said = crash_message(&report, written.as_ref().map(|result| result.as_deref().map_err(Clone::clone)));
    eprintln!("{said}");
    if handling.dialog {
        show_error_dialog(&handling.game, &said);
    }
    exit
}

/// Whether a run's end is a crash, and which (`Err`): a panic out of it, or an error
/// after a panic of its own meanwhile. Else how it ended (`Ok`).
fn crash_end(ended: std::thread::Result<AppExit>, panicked_meanwhile: bool) -> Result<AppExit, CrashEnd> {
    match ended {
        Err(payload) => Err(CrashEnd::Panicked(panic_text(&*payload))),
        Ok(AppExit::Error(code)) if panicked_meanwhile => Err(CrashEnd::ErrorAfterPanic(code.get())),
        Ok(exit) => Ok(exit),
    }
}

/// What the player is told: the game stopped, why in a line, and where the report is
/// (`written`: none if there was no folder to write it in, an error if it couldn't be).
pub fn crash_message(report: &CrashReport, written: Option<Result<&Path, String>>) -> String {
    let mut why = report.summary();
    if why.chars().count() > 400 {
        why = why.chars().take(400).collect::<String>() + "...";
    }
    let place = match written {
        Some(Ok(file)) => format!("What happened is written in:\n{}", file.display()),
        Some(Err(problem)) => format!("What happened couldn't be written down: {problem}"),
        None => "There's no folder to write down what happened in.".to_owned(),
    };
    format!("{} stopped because of an error:\n\n{why}\n\n{place}", report.game)
}

/// Shows a message box with an error sign, `title` and `text`, and waits for its OK:
/// for a game program to say what went wrong with no console window to say it in.
/// Not in an [unattended](is_unattended) run, and only on Windows: false then,
/// nothing shown. Unreal: `FMessageDialog::Open` (`FPlatformMisc::MessageBoxExt`),
/// which an `-unattended` run leaves out too.
pub fn show_error_dialog(title: &str, text: &str) -> bool {
    if is_unattended() {
        return false;
    }
    message_box(title, text)
}

#[cfg(windows)]
fn message_box(title: &str, text: &str) -> bool {
    const MB_ICONERROR: u32 = 0x10;
    const MB_SETFOREGROUND: u32 = 0x1_0000;
    let wide = |s: &str| s.replace('\0', " ").encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (text, title) = (wide(text), wide(title));
    // SAFETY: both texts end with a 0 and live until it returns; no owner window.
    unsafe { MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), MB_ICONERROR | MB_SETFOREGROUND) != 0 }
}

#[cfg(not(windows))]
fn message_box(_title: &str, _text: &str) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nos_crash_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    fn report(ended: CrashEnd, panics: Vec<PanicNote>) -> CrashReport {
        CrashReport {
            game: "Small Game".into(),
            build: BuildKind::Final,
            ended,
            time: 1_709_210_096,
            panics,
            log: vec!["[    1.000] info    level: opened Hall.level.ron".into()],
        }
    }

    fn note(message: &str) -> PanicNote {
        PanicNote {
            number: 0,
            thread: "main".into(),
            place: Some("src/main.rs:10:5".into()),
            message: message.into(),
            stack: Arc::new(Backtrace::disabled()),
        }
    }

    #[test]
    fn times_are_written_as_dates_in_utc() {
        assert_eq!(utc_time(0, " ", ":"), "1970-01-01 00:00:00");
        assert_eq!(utc_time(1_767_225_600, " ", ":"), "2026-01-01 00:00:00");
        assert_eq!(utc_time(1_709_210_096, "_", "-"), "2024-02-29_12-34-56", "a leap day");
        assert_eq!(utc_time(951_868_799, " ", ":"), "2000-02-29 23:59:59", "a leap day in a year of 400");
    }

    #[test]
    fn a_report_says_the_game_engine_build_panics_and_log() {
        let text = report(CrashEnd::Panicked("index out of bounds".into()), vec![note("index out of bounds")]).text();
        for part in [
            "Small Game stopped because of an error.",
            "Game: Small Game",
            &format!("Engine: {}", engine_version()),
            "Build: Final",
            "Time: 2024-02-29 12:34:56 UTC",
            "Ended: a panic: index out of bounds",
            "On thread 'main', at src/main.rs:10:5:\nindex out of bounds",
            "index out of bounds\nStack: not kept (run the game with RUST_BACKTRACE=1 for it)",
            "The log's last lines (1):\n[    1.000] info    level: opened Hall.level.ron",
        ] {
            assert!(text.contains(part), "{part:?} in:\n{text}");
        }
        let after_thread = report(CrashEnd::ErrorAfterPanic(1), vec![note("the renderer failed"), note("then this")]);
        assert_eq!(after_thread.summary(), "the renderer failed", "where it began");
        assert!(after_thread.text().contains("Ended: with error code 1, after a thread panicked"));
        assert_eq!(report(CrashEnd::ErrorAfterPanic(3), Vec::new()).summary(), "it ended with error code 3");
    }

    #[test]
    fn reports_are_written_by_time_and_only_the_newest_kept() {
        let dir = folder("written");
        let first = report(CrashEnd::Panicked("boom".into()), Vec::new());
        let file = first.write_into(&dir).unwrap();
        assert_eq!(file, dir.join("crash_2024-02-29_12-34-56.log"));
        assert!(std::fs::read_to_string(&file).unwrap().contains("Ended: a panic: boom"));
        assert_eq!(first.write_into(&dir).unwrap(), dir.join("crash_2024-02-29_12-34-56_2.log"), "the same second");
        std::fs::write(dir.join("notes.txt"), "the player's").unwrap();
        for _ in 0..KEPT_REPORTS + 3 {
            first.write_into(&dir).unwrap();
        }
        let names: Vec<String> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        assert_eq!(names.iter().filter(|name| name.starts_with("crash_")).count(), KEPT_REPORTS, "{names:?}");
        assert!(names.contains(&"notes.txt".to_owned()), "nothing else touched");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn what_the_player_is_told() {
        let crashed = report(CrashEnd::Panicked("boom".into()), Vec::new());
        let told = crash_message(&crashed, Some(Ok(Path::new("C:/Users/p/AppData/Local/Small Game/Crashes/crash_1.log"))));
        assert_eq!(told, "Small Game stopped because of an error:\n\nboom\n\nWhat happened is written in:\nC:/Users/p/AppData/Local/Small Game/Crashes/crash_1.log");
        assert!(crash_message(&crashed, Some(Err("access denied".into()))).ends_with("What happened couldn't be written down: access denied"));
        assert!(crash_message(&crashed, None).ends_with("There's no folder to write down what happened in."));
        let long = report(CrashEnd::Panicked("x".repeat(1000)), Vec::new());
        assert!(crash_message(&long, None).contains(&format!("{}...", "x".repeat(400))));
    }

    #[test]
    fn which_ends_are_crashes() {
        let panicked: std::thread::Result<AppExit> = Err(Box::new("boom"));
        assert_eq!(crash_end(panicked, false), Err(CrashEnd::Panicked("boom".into())));
        assert_eq!(crash_end(Ok(AppExit::from_code(1)), true), Err(CrashEnd::ErrorAfterPanic(1)), "the renderer's thread");
        assert_eq!(crash_end(Ok(AppExit::from_code(2)), false), Ok(AppExit::from_code(2)), "an error of its own, no panic");
        assert_eq!(crash_end(Ok(AppExit::Success), true), Ok(AppExit::Success), "a panic caught and dealt with");
    }

    #[test]
    fn a_run_that_panics_is_written_down_and_ends_with_rusts_code() {
        install_handler();
        let dir = folder("guarded");
        let handling = CrashHandling { game: "Small Game".into(), build: BuildKind::Development, folder: Some(dir.clone()), dialog: false };
        let exit = run_guarded(|| panic!("the guarded run's own panic"), &handling);
        assert_eq!(exit, AppExit::from_code(CRASH_EXIT_CODE));
        let files: Vec<PathBuf> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.path()).collect();
        assert_eq!(files.len(), 1, "{files:?}");
        let text = std::fs::read_to_string(&files[0]).unwrap();
        for part in ["Build: Development", "Ended: a panic: the guarded run's own panic", "the guarded run's own panic\nStack: ", "The log's last lines"] {
            assert!(text.contains(part), "{part:?} in:\n{text}");
        }
        assert!(text.contains(&format!("at {}:", file!())), "where it panicked: {text}");
        assert_eq!(run_guarded(|| AppExit::Success, &handling), AppExit::Success);
        assert_eq!(run_guarded(|| AppExit::from_code(4), &handling), AppExit::from_code(4), "no panic meanwhile");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "nothing more written");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_the_newest_lines_and_panics_are_kept() {
        let mut lines = VecDeque::new();
        for n in 0..KEPT_LOG_LINES + 5 {
            keep_newest(&mut lines, n, KEPT_LOG_LINES);
        }
        assert_eq!(lines.len(), KEPT_LOG_LINES);
        assert_eq!((lines.front(), lines.back()), (Some(&5), Some(&(KEPT_LOG_LINES + 4))));
        keep_log_line("a line of the log".into());
        assert!(recent_log_lines().len() <= KEPT_LOG_LINES);
    }
}
