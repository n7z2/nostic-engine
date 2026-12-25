//! The console: commands typed by a person (in the editor's Console tab and status
//! bar, or the game's own console line), what the log says ([`log`]), and stats
//! over the screen (`stats fps`, `stats times`).
//!
//! * A command is a name and words after it: `stats fps`, `time_scale 0.5`,
//!   `time_of_day 18`. The engine has a few of its own ([`ConsoleCommands`]: `help`,
//!   `stats`, `time_scale`); game code adds its own (`console.add_command`), each until
//!   the actor that added it ends. Names don't care about case.
//! * A command is run later the same frame, after the actors' turns, whoever asks:
//!   [`ConsoleInput::run`] (the editor's lines, `console.run` in game code, the
//!   game's console). Each is said in the log first (`> stats fps`), then what it
//!   says.
//! * `--run-commands "stats fps,stats times@120"` runs those as the program starts,
//!   or at that frame (Unreal: `-ExecCmds`); `--open-console "time_scale 0.5@300"` opens the
//!   game's console at that frame of play with that typed, for pictures.
//! * The game's console ([`GameConsole`]): Project Settings > Input > Console Key
//!   (`` ` `` at first) opens a line along the bottom of the game's screen while
//!   playing, with what the commands typed there said above it. While it's open
//!   it has the keys, as a text box does (the game reads none).
//!
//! Unreal: `IConsoleManager` (`RegisterConsoleCommand`), `UEngine::Exec`, the game
//! viewport's `UConsole` and its Console Keys, `stat fps` and `stat unit`.

pub mod log;
mod overlay;
#[cfg(test)]
mod tests;

use std::{collections::BTreeMap, sync::Arc};

use bevy::prelude::*;

use crate::{
    actor::{call_actor, ActorContext, Call, PlaySet},
    frame_timing::FrameTimes,
    world_rules::{clamp_time_scale, WorldRules},
    EngineMode,
};
pub use log::{LogLine, OutputLog};
pub use overlay::GameConsole;

/// The log's lines kept ([`OutputLog`]), commands ([`ConsoleCommands`],
/// [`ConsoleInput`]), stats over the screen ([`ShownStats`]) and the game's
/// console line ([`GameConsole`]).
pub struct ConsolePlugin;

impl Plugin for ConsolePlugin {
    fn build(&self, app: &mut App) {
        // The log's layer made it already, with what the log says.
        if !app.world().contains_resource::<OutputLog>() {
            app.init_resource::<OutputLog>();
        }
        let args: Vec<String> = std::env::args().collect();
        let mut input = ConsoleInput::default();
        input.later = commands_in_args(&args);
        app.insert_resource(input)
            .init_resource::<ConsoleCommands>()
            .init_resource::<ShownStats>()
            .add_systems(First, log::take_new_lines)
            .add_systems(Update, run_typed_commands.after(PlaySet::Actors).before(PlaySet::Movement));
        overlay::build(app);
    }
}

/// What a command of the engine or a tool does: given the world and the words
/// typed after its name.
pub type EngineCommand = fn(&mut World, &[String]);

/// A function of class `T` that a console command calls, with the words typed
/// after the command's name: `Self::set_speed` for
/// `fn set_speed(&mut self, ctx: &mut ActorContext, words: &[String])`.
pub type ConsoleFunction<T> = for<'a, 'b, 'w, 'c> fn(&'a mut T, &'b mut ActorContext<'w>, &'c [String]);

/// What runs a command.
#[derive(Clone)]
enum Runs {
    Engine(EngineCommand),
    /// An actor's: the Rust class's function (none for C++, whose header keeps it).
    Actor { owner: Entity, function: Option<Arc<dyn std::any::Any + Send + Sync>> },
}

/// A command that can be typed.
#[derive(Clone)]
pub struct ConsoleCommand {
    /// As it was added (`time_of_day`); typed in any case.
    pub name: String,
    /// What it does and what to type after it, for `help` and the editor's list.
    pub help: String,
    runs: Runs,
}

impl ConsoleCommand {
    /// The actor whose command it is; none for the engine's and tools'.
    pub fn owner(&self) -> Option<Entity> {
        match self.runs {
            Runs::Actor { owner, .. } => Some(owner),
            Runs::Engine(_) => None,
        }
    }
}

/// Every command that can be typed, by name. The engine's own are there from
/// the start; a tool adds its own with [`add`](Self::add), game code with
/// `console.add_command`. Unreal: `IConsoleManager` (`RegisterConsoleCommand`,
/// `UnregisterConsoleObject`, `FindConsoleObject`).
#[derive(Resource)]
pub struct ConsoleCommands {
    /// By name in small letters.
    list: BTreeMap<String, ConsoleCommand>,
}

impl Default for ConsoleCommands {
    fn default() -> Self {
        let mut commands = Self { list: BTreeMap::new() };
        commands.add("help", "Lists the commands, or says what one does: help stats", help);
        commands.add("stats", "Shows numbers over the view: stats fps (frames a second), stats times (each part's time), stats off", stats_command);
        commands.add("time_scale", "Plays the game slower or faster while playing: time_scale 0.5 (1 is normal)", time_scale_command);
        commands
    }
}

/// Whether `name` can be a command's: one word, nothing but letters, digits, `_`, `.` and `-`.
pub fn is_command_name(name: &str) -> bool {
    !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '.' | '-'))
}

impl ConsoleCommands {
    /// Adds a command of the engine or a tool, which `run` carries out. False,
    /// and nothing added, if the name can't be one ([`is_command_name`]) or is
    /// taken. Unreal: `IConsoleManager::RegisterConsoleCommand`.
    pub fn add(&mut self, name: &str, help: &str, run: EngineCommand) -> bool {
        self.add_runs(name, help, Runs::Engine(run))
    }

    fn add_runs(&mut self, name: &str, help: &str, runs: Runs) -> bool {
        let key = name.to_lowercase();
        if !is_command_name(name) || self.list.contains_key(&key) {
            return false;
        }
        self.list.insert(key, ConsoleCommand { name: name.to_owned(), help: help.trim().to_owned(), runs });
        true
    }

    /// An actor's command, calling it back ([`Call::ConsoleCommand`]). Another of
    /// its own by that name is replaced.
    pub(crate) fn add_for_actor(&mut self, owner: Entity, name: &str, help: &str, function: Option<Arc<dyn std::any::Any + Send + Sync>>) -> bool {
        if self.find(name).is_some_and(|c| c.owner() == Some(owner)) {
            self.list.remove(&name.to_lowercase());
        }
        self.add_runs(name, help, Runs::Actor { owner, function })
    }

    /// Takes a command away; false if there's none by that name. Unreal:
    /// `IConsoleManager::UnregisterConsoleObject`.
    pub fn remove(&mut self, name: &str) -> bool {
        self.list.remove(&name.to_lowercase()).is_some()
    }

    /// Takes away `owner`'s command `name`, not another's.
    pub(crate) fn remove_for_actor(&mut self, owner: Entity, name: &str) -> bool {
        if self.find(name).is_some_and(|c| c.owner() == Some(owner)) {
            return self.remove(name);
        }
        false
    }

    /// Every command of `owner` gone: it ended.
    pub(crate) fn clear_for(&mut self, owner: Entity) {
        self.list.retain(|_, c| c.owner() != Some(owner));
    }

    /// The command of that name, any case. Unreal: `IConsoleManager::FindConsoleObject`.
    pub fn find(&self, name: &str) -> Option<&ConsoleCommand> {
        self.list.get(&name.to_lowercase())
    }

    /// Every command, by name.
    pub fn iter(&self) -> impl Iterator<Item = &ConsoleCommand> {
        self.list.values()
    }

    /// The commands whose names start with the first word of `typed` (any case),
    /// those it names exactly first: what the editor's line and the game's
    /// console offer while one is typed. None for nothing typed.
    pub fn matching(&self, typed: &str) -> Vec<&ConsoleCommand> {
        let Some(first) = typed.split_whitespace().next().map(str::to_lowercase) else { return Vec::new() };
        let mut found: Vec<&ConsoleCommand> = self.list.iter().filter(|(key, _)| key.starts_with(&first)).map(|(_, c)| c).collect();
        found.sort_by_key(|c| c.name.to_lowercase() != first);
        found
    }
}

/// Commands waiting to run, and those run before. Unreal: the console's
/// history (`HistoryBuffer`) and `UKismetSystemLibrary::ExecuteConsoleCommand`.
#[derive(Resource, Default)]
pub struct ConsoleInput {
    waiting: Vec<String>,
    history: Vec<String>,
    /// From `--run-commands`: each with the frame it runs at.
    later: Vec<(u32, String)>,
}

impl ConsoleInput {
    /// How many it keeps in its history.
    pub const HISTORY: usize = 50;

    /// Runs `line` (a command and the words after it) later this frame, after
    /// the actors' turns, or next frame if that's past; it goes into the history.
    pub fn run(&mut self, line: &str) {
        let line = line.trim();
        if line.is_empty() {
            return;
        }
        self.waiting.push(line.to_owned());
        self.history.retain(|old| old != line);
        self.history.push(line.to_owned());
        if self.history.len() > Self::HISTORY {
            self.history.remove(0);
        }
    }

    /// The lines run, oldest first (each once, where it was last).
    pub fn history(&self) -> &[String] {
        &self.history
    }
}

/// `--run-commands "stats fps,time_scale 0.5@120"`: each command, run at frame 1 or
/// the frame after its `@`.
fn commands_in_args(args: &[String]) -> Vec<(u32, String)> {
    let Some(list) = args.iter().position(|a| a == "--run-commands").and_then(|i| args.get(i + 1)) else { return Vec::new() };
    list.split(',')
        .filter_map(|item| {
            let (line, frame) = match item.rsplit_once('@') {
                Some((line, frame)) if frame.trim().parse::<u32>().is_ok() => (line, frame.trim().parse().unwrap_or(1)),
                _ => (item, 1),
            };
            let line = line.trim();
            (!line.is_empty()).then(|| (frame, line.to_owned()))
        })
        .collect()
}

/// The words after a command's name: split at spaces, `"quoted words"` kept as one.
pub fn split_words(line: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut quoted = false;
    let mut any = false;
    for c in line.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                any = true;
            }
            c if c.is_whitespace() && !quoted => {
                if any {
                    words.push(std::mem::take(&mut word));
                    any = false;
                }
            }
            c => {
                word.push(c);
                any = true;
            }
        }
    }
    if any {
        words.push(word);
    }
    words
}

/// Runs what was asked since last frame, and `--run-commands`' at their frames.
fn run_typed_commands(world: &mut World, mut frame: Local<u32>) {
    *frame += 1;
    let now = *frame;
    let mut input = world.resource_mut::<ConsoleInput>();
    let mut lines = std::mem::take(&mut input.waiting);
    let (due, later): (Vec<_>, Vec<_>) = std::mem::take(&mut input.later).into_iter().partition(|(at, _)| *at <= now);
    input.later = later;
    lines.extend(due.into_iter().map(|(_, line)| line));
    for line in lines {
        run_command(world, &line);
    }
}

/// Runs `line` now: said in the log, then its command carried out. False if
/// there's no such command (the log says so). Unreal: `UEngine::Exec`.
pub fn run_command(world: &mut World, line: &str) -> bool {
    let line = line.trim();
    let mut words = split_words(line);
    if words.is_empty() {
        return false;
    }
    let name = words.remove(0);
    info!(target: "console", "> {line}");
    let Some(command) = world.resource::<ConsoleCommands>().find(&name).cloned() else {
        warn!(target: "console", "No command \"{name}\" (help lists them)");
        return false;
    };
    match command.runs {
        Runs::Engine(run) => run(world, &words),
        Runs::Actor { owner, function } => call_actor(world, owner, Call::ConsoleCommand(&command.name, &words, function.as_deref())),
    }
    true
}

fn help(world: &mut World, words: &[String]) {
    let commands = world.resource::<ConsoleCommands>();
    if let Some(name) = words.first() {
        match commands.find(name) {
            Some(command) => info!(target: "console", "{}: {}", command.name, command.help),
            None => warn!(target: "console", "No command \"{name}\" (help lists them)"),
        }
        return;
    }
    let mut said = String::from("Commands:");
    for command in commands.iter() {
        said.push_str(&format!("\n  {}: {}", command.name, command.help));
    }
    info!(target: "console", "{said}");
}

/// Which numbers are shown over the view (`stats fps`, `stats times`). The game's
/// screen shows them in its top right corner; the editor's viewport draws them
/// itself ([`on_screen`](Self::on_screen) off). Unreal: a viewport's enabled stats.
#[derive(Resource, Clone, Copy, Debug, PartialEq)]
pub struct ShownStats {
    /// Frames a second and the frame's time (`stats fps`).
    pub fps: bool,
    /// The frame's time and its parts': the game's schedules and the drawing
    /// (`stats times`).
    pub times: bool,
    /// Drawn over the game's screen by the engine. Off where a tool draws them
    /// over its own view of the game instead (the editor).
    pub on_screen: bool,
}

impl Default for ShownStats {
    fn default() -> Self {
        Self { fps: false, times: false, on_screen: true }
    }
}

impl ShownStats {
    /// Any is shown.
    pub fn any(&self) -> bool {
        self.fps || self.times
    }
}

/// `stats fps`, `stats times` (each turned on or off), `stats off`.
fn stats_command(world: &mut World, words: &[String]) {
    let mut shown = world.resource_mut::<ShownStats>();
    match words.first().map(|w| w.to_lowercase()).as_deref() {
        Some("fps") => shown.fps = !shown.fps,
        Some("times") => shown.times = !shown.times,
        Some("off") => {
            shown.fps = false;
            shown.times = false;
        }
        _ => warn!(target: "console", "stats fps, stats times or stats off"),
    }
}

/// `time_scale 0.5`: [`WorldRules::time_scale`] while playing, as `world.set_time_scale`.
fn time_scale_command(world: &mut World, words: &[String]) {
    let Some(scale) = words.first().and_then(|w| w.parse::<f32>().ok()).and_then(clamp_time_scale) else {
        warn!(target: "console", "time_scale and how fast: time_scale 0.5 (1 is normal)");
        return;
    };
    if world.get_resource::<State<EngineMode>>().is_none_or(|mode| *mode.get() != EngineMode::Playing) {
        warn!(target: "console", "time_scale: only while playing");
        return;
    }
    world.get_resource_or_init::<WorldRules>().time_scale = scale;
    info!(target: "console", "Time goes at {scale} times its speed");
}

/// How good a time is, for its colour: within the frame time aimed for, near
/// it, or over. Unreal: `stat unit`'s green, yellow and red.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatRating {
    Good,
    Slow,
    TooSlow,
}

/// One line of the stats over the view: its name, the number as it's shown, and how good.
#[derive(Clone, Debug, PartialEq)]
pub struct StatLine {
    pub name: String,
    pub value: String,
    pub rating: StatRating,
}

/// Times over this are Slow, and over [`TOO_SLOW_MS`] Too Slow: 30 and 20 frames
/// a second (Unreal's `stat unit` colours).
pub const SLOW_MS: f32 = 1000.0 / 30.0;
pub const TOO_SLOW_MS: f32 = 50.0;

fn rating(ms: f32) -> StatRating {
    if ms > TOO_SLOW_MS {
        StatRating::TooSlow
    } else if ms > SLOW_MS {
        StatRating::Slow
    } else {
        StatRating::Good
    }
}

/// The stats lines `shown` asks for, worked out from the frames of the last
/// half second: `62 FPS  16.1 ms` for `stats fps`; Frame, Game (the game's
/// schedules) and Draw (the render world's time) for `stats times`. Empty with
/// nothing shown or no frames yet. Unreal: `stat fps`, `stat unit`'s Frame, Game, Draw.
pub fn stat_lines(shown: &ShownStats, times: &FrameTimes) -> Vec<StatLine> {
    let mut lines = Vec::new();
    let mut count = 0u32;
    let (mut total, mut game, mut draw) = (0.0f32, 0.0f32, 0.0f32);
    for frame in times.frames.iter().rev() {
        if total >= 500.0 && count > 0 {
            break;
        }
        count += 1;
        total += frame.total.as_secs_f32() * 1000.0;
        game += frame.schedules.iter().sum::<std::time::Duration>().as_secs_f32() * 1000.0;
        draw += frame.render.as_secs_f32() * 1000.0;
    }
    if count == 0 || !shown.any() {
        return lines;
    }
    let n = count as f32;
    let (frame, game, draw) = (total / n, game / n, draw / n);
    let ms = |ms: f32| format!("{ms:.1} ms");
    if shown.fps {
        let fps = if frame > 0.0 { 1000.0 / frame } else { 0.0 };
        lines.push(StatLine { name: format!("{fps:.0} FPS"), value: ms(frame), rating: rating(frame) });
    }
    if shown.times {
        lines.push(StatLine { name: "Frame".into(), value: ms(frame), rating: rating(frame) });
        lines.push(StatLine { name: "Game".into(), value: ms(game), rating: rating(game) });
        lines.push(StatLine { name: "Draw".into(), value: ms(draw), rating: rating(draw) });
    }
    lines
}
