//! The log's lines, kept for the editor's Console tab and the game's console:
//! each with its time, how bad it is and its category. Unreal: the Output Log's
//! history (`FOutputLogHistory`), its verbosities and log categories.
//!
//! Bevy's log ([`bevy::log::LogPlugin`]) hands every message that passes its
//! filter to [`log_layer`], which keeps it in a list shared with the app
//! ([`LogSink`]); each frame starts by moving the new ones into [`OutputLog`].

use std::{
    collections::{BTreeSet, VecDeque},
    fmt::Write as _,
    sync::{Arc, Mutex},
    time::Instant,
};

use bevy::{
    log::{tracing_subscriber::{layer::Context, Layer}, BoxedLayer},
    prelude::*,
};
use tracing::{field::{Field, Visit}, Event, Level, Subscriber};

use crate::actor::LogLevel;

/// One line of the log. Unreal: a line of the Output Log (`FBufferedLine`).
#[derive(Clone, Debug, PartialEq)]
pub struct LogLine {
    /// Counted from 0 since the program started; never used again, also after
    /// [`OutputLog::clear`], so a tool can keep its place by it.
    pub number: u64,
    /// Seconds since the program started.
    pub seconds: f64,
    /// Debug and trace lines (shown only when `RUST_LOG` asks for them) count as `Info`.
    pub level: LogLevel,
    /// What it's about: the engine's module (`sound`, `bake`), `game` for game
    /// code's `log`, `console` for commands and what they say, the editor's
    /// `editor`, or another library's name (`bevy_render`, `wgpu_core`).
    /// Unreal: the log category (`LogTemp`, `LogAudio`).
    pub category: String,
    /// What it says; it may have several lines.
    pub message: String,
}

/// What the log said, newest last: at most [`OutputLog::KEPT`] lines, the
/// oldest let go first. Filled by [`log_layer`] (the engine's `LogPlugin` has
/// it); without it, by [`OutputLog::push`] alone. Unreal: the Output Log's history.
#[derive(Resource, Default)]
pub struct OutputLog {
    lines: VecDeque<LogLine>,
    next: u64,
    sink: Option<LogSink>,
    /// The categories said since the start or the last clear.
    categories: BTreeSet<String>,
}

impl OutputLog {
    /// How many lines it keeps.
    pub const KEPT: usize = 20_000;

    fn with_sink(sink: LogSink) -> Self {
        Self { sink: Some(sink), ..default() }
    }

    /// Every line kept, oldest first.
    pub fn lines(&self) -> &VecDeque<LogLine> {
        &self.lines
    }

    /// The line numbered `number`, if it's still kept.
    pub fn line(&self, number: u64) -> Option<&LogLine> {
        let first = self.lines.front()?.number;
        self.lines.get(usize::try_from(number.checked_sub(first)?).ok()?)
    }

    /// The lines numbered `number` and after.
    pub fn since(&self, number: u64) -> impl Iterator<Item = &LogLine> {
        let first = self.lines.front().map_or(0, |line| line.number);
        let skip = usize::try_from(number.saturating_sub(first)).unwrap_or(usize::MAX);
        self.lines.iter().skip(skip)
    }

    /// The number the next line will have: it changes whenever a line comes.
    pub fn next_number(&self) -> u64 {
        self.next
    }

    /// Forgets every line kept (new ones still come). Unreal: the Output Log's Clear Log.
    pub fn clear(&mut self) {
        self.lines.clear();
        self.categories.clear();
    }

    /// Every category said since the start or the last [`clear`](Self::clear), by
    /// name (one whose lines were all let go of too), kept as lines come in.
    pub fn categories(&self) -> &BTreeSet<String> {
        &self.categories
    }

    /// Adds a line now, as the log would.
    pub fn push(&mut self, seconds: f64, level: LogLevel, category: &str, message: &str) {
        if !self.categories.contains(category) {
            self.categories.insert(category.to_owned());
        }
        self.lines.push_back(LogLine { number: self.next, seconds, level, category: category.to_owned(), message: message.to_owned() });
        self.next += 1;
        while self.lines.len() > Self::KEPT {
            self.lines.pop_front();
        }
    }

    /// Moves in what the log said since last time.
    fn take_from_sink(&mut self) {
        let Some(sink) = &self.sink else { return };
        let said = std::mem::take(&mut *sink.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner()));
        for line in said {
            self.push(line.seconds, line.level, &line.category, &line.message);
        }
    }
}

/// A message as the log layer took it, before the app takes it in.
struct Said {
    seconds: f64,
    level: LogLevel,
    category: String,
    message: String,
}

/// The lines the log layer took and the app hasn't yet: shared between them.
#[derive(Clone, Default)]
struct LogSink(Arc<Mutex<VecDeque<Said>>>);

/// For [`bevy::log::LogPlugin::custom_layer`]: every message that passes the
/// log's filter goes into this app's [`OutputLog`] too.
pub fn log_layer(app: &mut App) -> Option<BoxedLayer> {
    let sink = LogSink::default();
    app.insert_resource(OutputLog::with_sink(sink.clone()));
    Some(Box::new(CaptureLayer { sink, started: Instant::now() }))
}

/// Each frame, first: the lines said since the last.
pub(super) fn take_new_lines(mut log: ResMut<OutputLog>) {
    log.take_from_sink();
}

struct CaptureLayer {
    sink: LogSink,
    started: Instant,
}

impl<S: Subscriber> Layer<S> for CaptureLayer {
    fn on_event(&self, event: &Event<'_>, _ctx: Context<'_, S>) {
        let metadata = event.metadata();
        // Bevy's renderer marks each frame for Tracy with a line of its own
        // (`--features bevy/trace_tracy`): not kept, as Bevy's own log leaves it out.
        if metadata.fields().field("tracy.frame_mark").is_some() {
            return;
        }
        let level = match *metadata.level() {
            Level::ERROR => LogLevel::Error,
            Level::WARN => LogLevel::Warning,
            _ => LogLevel::Info,
        };
        let mut text = MessageText::default();
        event.record(&mut text);
        let said = Said { seconds: self.started.elapsed().as_secs_f64(), level, category: category_of(metadata.target()), message: text.0 };
        let mut sink = self.sink.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        sink.push_back(said);
        // Nobody takes them (an app that stopped updating): the oldest go.
        while sink.len() > OutputLog::KEPT {
            sink.pop_front();
        }
    }
}

/// The message, and any other fields after it (`key=value`).
#[derive(Default)]
pub(crate) struct MessageText(pub(crate) String);

impl Visit for MessageText {
    fn record_str(&mut self, field: &Field, value: &str) {
        if field.name() == "message" {
            self.0.insert_str(0, value);
        } else {
            let _ = write!(self.0, " {}={value}", field.name());
        }
    }

    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        if field.name() == "message" {
            self.0.insert_str(0, &format!("{value:?}"));
        } else if !field.name().starts_with("log.") {
            // (`log.target`, `log.file`...: where a line from the `log` crate came from.)
            let _ = write!(self.0, " {}={value:?}", field.name());
        }
    }
}

/// A log target's category: `nos_engine::sound::zones` is `sound`, the editor's
/// modules `editor`, `game` and `console` themselves, anything else its library's name.
pub fn category_of(target: &str) -> String {
    let mut parts = target.split("::");
    let first = parts.next().unwrap_or_default();
    match first {
        "nos_engine" => parts.next().unwrap_or(first).to_owned(),
        _ => first.to_owned(),
    }
}
