//! How long each frame takes, and what in it: what `stats times` and the
//! editor's Profiler show. Unreal: `stat unit`, its hitch log, the CSV profiler
//! (`-csvCaptureFrames`) and Unreal Insights' timing view.
//!
//! * Every frame is timed whole and by schedule (First, PreUpdate, Update,
//!   PostUpdate, Last... in the order they run), with the render world's own
//!   time beside it ([`FrameTimes`]), and the graphics card's where it can say
//!   (Bevy's render diagnostics: timestamp queries, a few frames late).
//! * **Parts** ([`TimedPart`]), while a tool asks for them
//!   ([`FrameTimes::ask_for_parts`]: the editor's Profiler while it's shown) or
//!   with `--profile`: each game class's events and ticks, the engine's jobs (a
//!   navigation mesh, a light bake, a sound read), the graphics card's passes,
//!   and in a build with the engine's `profiler` feature each system's time with
//!   its schedule (Bevy's tracing spans).
//! * **Always on**, asked or not: the marks between schedules (about 9 µs a
//!   frame), the render world's clock, and wherever something is drawn Bevy's
//!   render diagnostics (timestamp and pipeline-statistics queries on Bevy's
//!   passes, read back a few frames later, into its `DiagnosticsStore`): no
//!   difference seen in the Apartment's frames, in the editor or the game (item
//!   45). Classes and jobs cost a check of a flag each while unasked.
//! * The `profiler` feature is **off by default** (`cargo build --features
//!   nos_engine/profiler` to measure systems), as Unreal's named events are
//!   asked for (`-statnamedevents`): with it, Bevy's spans around every system
//!   and schedule go through the log's layers every frame, asked or not (its
//!   filter, its lines' formatting, its error layer), about 1.3 ms of the
//!   Apartment's 12 in the editor and 3 of 14.5 in the game (item 45).
//! * A frame slower than [`FrameTimes::hitch`] is a **hitch** (a freeze): written
//!   into the log with its schedules, and its slowest systems while parts are measured.
//! * `--frame-times FILE` writes every frame's times to FILE (CSV, in
//!   milliseconds) as the program ends: the hidden runs that time the editor;
//!   with `--profile` their parts too, to FILE's `-parts.csv`.
//!
//! Bevy's tracing also feeds Tracy (`--features bevy/trace_tracy`), for a look
//! at every system over time.

use std::{
    cell::Cell,
    collections::{HashMap, VecDeque},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};

use bevy::{
    app::MainScheduleOrder,
    diagnostic::DiagnosticsStore,
    ecs::schedule::{ExecutorKind, InternedScheduleLabel, ScheduleLabel},
    log::{tracing_subscriber::{layer::Context, registry::LookupSpan, Layer}, BoxedLayer},
    prelude::*,
    render::{diagnostic::RenderDiagnosticsPlugin, renderer::RenderDevice, settings::WgpuFeatures, Render, RenderApp, RenderSet},
};
use tracing::{field::{Field, Visit}, span::{Attributes, Id}, Subscriber};

/// Times the frames ([`FrameTimes`]).
pub struct FrameTimingPlugin;

impl Plugin for FrameTimingPlugin {
    fn build(&self, app: &mut App) {
        let args: Vec<String> = std::env::args().collect();
        let mut times = FrameTimes::new();
        times.file = file_arg(&args);
        times.parts_always = args.iter().any(|a| a == "--profile");
        app.insert_resource(times).add_systems(Last, write_file_at_exit);
        // The graphics card's time of each pass, where there's one drawing.
        let draws = app.get_sub_app(RenderApp).is_some() && app.world().contains_resource::<DiagnosticsStore>();
        if draws && !app.is_plugin_added::<RenderDiagnosticsPlugin>() {
            app.add_plugins(RenderDiagnosticsPlugin);
        }
    }

    /// After every plugin has added its schedules: a mark before the first and
    /// after each.
    fn finish(&self, app: &mut App) {
        let labels = app.world().resource::<MainScheduleOrder>().labels.clone();
        let mut names = Vec::new();
        for (i, label) in labels.iter().enumerate() {
            names.push(schedule_name(*label));
            single_threaded(app, Mark(i + 1));
            app.add_systems(Mark(i + 1), move |mut times: ResMut<FrameTimes>| times.mark(i + 1));
            app.world_mut().resource_mut::<MainScheduleOrder>().insert_after(*label, Mark(i + 1));
        }
        single_threaded(app, Mark(0));
        app.add_systems(Mark(0), start_frame);
        app.world_mut().resource_mut::<MainScheduleOrder>().insert_before(labels[0], Mark(0));
        let gpu = match app.world().get_resource::<RenderDevice>() {
            Some(device) if device.features().contains(WgpuFeatures::TIMESTAMP_QUERY) && app.is_plugin_added::<RenderDiagnosticsPlugin>() => GpuTiming::Measured,
            Some(_) => GpuTiming::NotOnThisCard,
            None => GpuTiming::NothingDrawn,
        };
        let mut times = app.world_mut().resource_mut::<FrameTimes>();
        times.schedules = names;
        times.gpu_timing = gpu;
        let clock = app.world().resource::<FrameTimes>().render.clone();
        if let Some(render) = app.get_sub_app_mut(RenderApp) {
            let (start, end) = (clock.clone(), clock);
            let render = render.add_systems(Render, (move || start.start()).before(RenderSet::ExtractCommands));
            render.add_systems(Render, (move || end.end()).after(RenderSet::PostCleanup));
        }
    }
}

/// A mark's one small system run where it is, not handed to other threads:
/// all the marks of a frame cost about 5 µs instead of 30 (`what_the_marks_cost`,
/// with Bevy's minimal plugins).
fn single_threaded(app: &mut App, mark: Mark) {
    app.edit_schedule(mark, |schedule| {
        schedule.set_executor_kind(ExecutorKind::SingleThreaded);
    });
}

/// A mark between two of the main schedules.
#[derive(ScheduleLabel, Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Mark(usize);

/// "Update" for `Update`.
fn schedule_name(label: InternedScheduleLabel) -> String {
    format!("{label:?}")
}

/// One frame: how long it took, and in what.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FrameTime {
    /// Counted from 1, the first frame the app runs.
    pub frame: u64,
    /// From the start of this frame to the start of the next.
    pub total: Duration,
    /// Each main schedule's time, in the order of [`FrameTimes::schedules`].
    pub schedules: Vec<Duration>,
    /// The render world's last frame (it draws the frame before, alongside).
    pub render: Duration,
    /// The graphics card's time drawing a frame, measured a few frames before
    /// and new since the last: none when it had nothing new, or can't say
    /// ([`FrameTimes::gpu_timing`]).
    pub gpu: Option<Duration>,
    /// The triangles the graphics card drew in that frame (its pipeline
    /// statistics), where it counts them.
    pub gpu_triangles: Option<u64>,
    /// The slowest systems, slowest first: only while parts are measured.
    pub slowest_systems: Vec<(String, Duration)>,
    /// What the frame's time went on, while parts are measured
    /// ([`FrameTimes::ask_for_parts`]): systems, classes, jobs, the graphics
    /// card's passes. Empty otherwise.
    pub parts: Vec<TimedPart>,
}

/// What a [`TimedPart`] is: what the Profiler groups the time by.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum PartKind {
    /// A system: of a schedule of the game's world (its group), or of the
    /// render world's (`Render`). Measured only in builds with Bevy's tracing
    /// (the engine's `profiler` feature, off by default).
    System,
    /// A game class's events, timers and ticks, all its objects' together, C++
    /// or Rust: its count is how many were called.
    Class,
    /// An engine job that ended since the frame before, with all of its time: a
    /// navigation mesh, a light bake, a sound read. Mostly on other threads,
    /// beside the frames.
    Job,
    /// A pass of drawing, as the graphics card timed it (a few frames late).
    GpuPass,
}

/// A part of a frame and its time. Unreal: a timer of Insights' timing view.
#[derive(Clone, Debug, PartialEq)]
pub struct TimedPart {
    pub kind: PartKind,
    /// A system's schedule ("Update"; "Render" for the render world's); empty
    /// for the others.
    pub group: Arc<str>,
    pub name: Arc<str>,
    pub time: Duration,
    /// How many times it ran in the frame (a class: how many of its objects' events).
    pub count: u32,
}

/// Whether the graphics card's time can be had.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GpuTiming {
    /// Nothing is drawn (a test, a program without a window).
    #[default]
    NothingDrawn,
    /// This graphics card or its driver gives no timestamps.
    NotOnThisCard,
    /// Measured each frame (Bevy's render diagnostics).
    Measured,
}

impl FrameTime {
    /// What wasn't in a schedule: waiting for the render world and the window,
    /// handing the frame over to be drawn.
    pub fn other(&self) -> Duration {
        self.total.saturating_sub(self.schedules.iter().sum())
    }
}

/// The last frames' times ([`FrameTimingPlugin`]). Unreal: `stat unit`'s Frame,
/// Game and Draw, and the hitch log.
#[derive(Resource)]
pub struct FrameTimes {
    /// The main schedules' names, as [`FrameTime::schedules`] has them.
    pub schedules: Vec<String>,
    /// A frame that takes longer is a hitch, written into the log.
    pub hitch: Duration,
    /// The last frames, oldest first: [`FrameTimes::KEPT`] of them, or all with
    /// `--frame-times`.
    pub frames: VecDeque<FrameTime>,
    /// Whether the graphics card's time is measured.
    pub gpu_timing: GpuTiming,
    file: Option<PathBuf>,
    frame: u64,
    started: Option<Instant>,
    marks: Vec<Option<Instant>>,
    render: RenderClock,
    /// Parts measured from the start to the end (`--profile`).
    parts_always: bool,
    /// The last frame a tool asked for parts in.
    parts_asked: Option<u64>,
    /// Each system's schedule, by the system's name, and when that was looked up.
    system_schedules: HashMap<Arc<str>, Arc<str>>,
    schedules_looked_up: Option<Instant>,
    /// A system ran that isn't in it: look again.
    schedules_stale: bool,
    /// When the last graphics card's times came.
    gpu_at: Option<Instant>,
    /// This frame's parts are measured.
    measuring: bool,
}

impl Default for FrameTimes {
    fn default() -> Self {
        Self::new()
    }
}

impl FrameTimes {
    fn new() -> Self {
        Self {
            schedules: Vec::new(),
            hitch: Duration::from_millis(100),
            frames: VecDeque::new(),
            gpu_timing: GpuTiming::NothingDrawn,
            file: None,
            frame: 0,
            started: None,
            marks: Vec::new(),
            render: RenderClock::default(),
            parts_always: false,
            parts_asked: None,
            system_schedules: HashMap::new(),
            schedules_looked_up: None,
            schedules_stale: true,
            gpu_at: None,
            measuring: false,
        }
    }
}

impl FrameTimes {
    /// How many frames are kept without `--frame-times`: ten seconds at 60.
    pub const KEPT: usize = 600;

    /// The last whole frame.
    pub fn last(&self) -> Option<&FrameTime> {
        self.frames.back()
    }

    /// The slowest of the last whole frames.
    pub fn worst(&self) -> Option<&FrameTime> {
        self.frames.iter().max_by_key(|f| f.total)
    }

    /// Measures each frame's parts ([`FrameTime::parts`]) from the next frame
    /// on, for as long as it's asked every frame: a tool asks while it shows them
    /// (the editor's Profiler tab), and they stop the frame after it doesn't.
    /// Unreal: starting a trace (`Trace.Start`).
    pub fn ask_for_parts(&mut self) {
        self.parts_asked = Some(self.frame);
    }

    /// Whether this frame's parts are being measured.
    pub fn measures_parts(&self) -> bool {
        self.measuring
    }

    /// Parts measured from now on, or not; parts of before thrown away.
    fn set_measuring(&mut self, on: bool) {
        if on == self.measuring {
            return;
        }
        self.measuring = on;
        if on {
            MEASURING_APPS.fetch_add(1, Ordering::Relaxed);
            clear_parts();
        } else {
            MEASURING_APPS.fetch_sub(1, Ordering::Relaxed);
        }
    }

    fn start_frame(&mut self, gpu: Option<GpuFrame>) {
        let now = Instant::now();
        let measured = self.measuring;
        if let Some(started) = self.started {
            let mut frame = FrameTime { frame: self.frame, total: now - started, render: self.render.last(), ..default() };
            let mut before = started;
            for mark in &self.marks[1..] {
                let at = mark.unwrap_or(before);
                frame.schedules.push(at.saturating_duration_since(before));
                before = at;
            }
            if let Some(gpu) = gpu {
                frame.gpu = Some(gpu.total);
                frame.gpu_triangles = gpu.triangles;
                if measured {
                    frame.parts.extend(gpu.passes.into_iter().map(|(name, time)| TimedPart { kind: PartKind::GpuPass, group: "".into(), name, time, count: 1 }));
                }
            }
            if measured {
                self.take_parts(&mut frame);
            }
            if frame.total > self.hitch {
                warn!("Hitch: {}", frame.describe(&self.schedules));
            }
            self.frames.push_back(frame);
            if self.file.is_none() && self.frames.len() > Self::KEPT {
                self.frames.pop_front();
            }
        }
        self.frame += 1;
        let asked = self.parts_asked.is_some_and(|at| at + 1 >= self.frame);
        self.set_measuring(self.parts_always || asked);
        self.started = Some(now);
        self.marks = vec![None; self.schedules.len() + 1];
        self.marks[0] = Some(now);
    }

    /// The systems', classes' and jobs' times since the frame before, into `frame`.
    fn take_parts(&mut self, frame: &mut FrameTime) {
        let systems = take_system_times();
        let mut by_group: HashMap<Arc<str>, (Duration, u32)> = HashMap::new();
        let mut slowest: Vec<(Arc<str>, Duration)> = Vec::new();
        for (name, (time, count)) in systems {
            let group = match self.system_schedules.get(&name) {
                Some(group) => group.clone(),
                None => {
                    self.schedules_stale = true;
                    Arc::from(RENDER_GROUP)
                }
            };
            slowest.push((name.clone(), time));
            if time < SMALL_PART {
                let small = by_group.entry(group).or_default();
                small.0 += time;
                small.1 += count;
            } else {
                frame.parts.push(TimedPart { kind: PartKind::System, group, name, time, count });
            }
        }
        for (group, (time, count)) in by_group {
            frame.parts.push(TimedPart { kind: PartKind::System, group, name: format!("{count} smaller ones").into(), time, count });
        }
        slowest.sort_by(|a, b| b.1.cmp(&a.1));
        frame.slowest_systems = slowest.into_iter().take(5).map(|(name, time)| (name.to_string(), time)).collect();
        if let Some(mut parts) = PARTS.lock().ok().and_then(|mut parts| parts.take()) {
            for (kind, list) in [(PartKind::Class, &mut parts.0), (PartKind::Job, &mut parts.1)] {
                frame.parts.extend(list.drain().map(|(name, (time, count))| TimedPart { kind, group: "".into(), name: name.into(), time, count }));
            }
        }
        frame.parts.sort_by(|a, b| a.kind.cmp(&b.kind).then(b.time.cmp(&a.time)));
    }

    /// Each system's schedule, from the schedules of `world`: again when a
    /// system ran that it didn't have, at most once a second. Systems of none
    /// are the render world's.
    fn look_up_schedules(&mut self, world: &World) {
        if !self.schedules_stale || self.schedules_looked_up.is_some_and(|at| at.elapsed() < Duration::from_secs(1)) {
            return;
        }
        self.schedules_stale = false;
        self.schedules_looked_up = Some(Instant::now());
        let Some(schedules) = world.get_resource::<Schedules>() else { return };
        for (label, schedule) in schedules.iter() {
            let group: Arc<str> = format!("{label:?}").into();
            if group.starts_with("Mark(") {
                continue;
            }
            let Ok(systems) = schedule.systems() else { continue };
            for (_, system) in systems {
                let name: &str = &system.name();
                if !self.system_schedules.contains_key(name) {
                    self.system_schedules.insert(name.into(), group.clone());
                }
            }
        }
    }

    fn mark(&mut self, i: usize) {
        if let Some(mark) = self.marks.get_mut(i) {
            *mark = Some(Instant::now());
        }
    }

    /// Every frame's times as CSV, in milliseconds: frame, total, each
    /// schedule, other, render, the graphics card's (empty if none came), the
    /// slowest systems (in quotes).
    pub fn csv(&self) -> String {
        csv_of(&self.schedules, self.frames.iter())
    }

    /// The parts of every frame that has them, as CSV: frame, kind, group,
    /// name, milliseconds, count; names in quotes.
    pub fn parts_csv(&self) -> String {
        parts_csv_of(self.frames.iter())
    }
}

/// [`FrameTimes::csv`] of `frames`, with these schedules.
pub fn csv_of<'a>(schedules: &[String], frames: impl Iterator<Item = &'a FrameTime>) -> String {
    let mut text = format!("frame,total,{},other,render,gpu,slowest systems\n", schedules.join(","));
    let ms = |d: &Duration| format!("{:.2}", d.as_secs_f64() * 1000.0);
    for frame in frames {
        let schedules: Vec<String> = frame.schedules.iter().map(ms).collect();
        let systems: Vec<String> = frame.slowest_systems.iter().map(|(name, d)| format!("{name} {}", ms(d))).collect();
        text += &format!(
            "{},{},{},{},{},{},{}\n",
            frame.frame,
            ms(&frame.total),
            schedules.join(","),
            ms(&frame.other()),
            ms(&frame.render),
            frame.gpu.as_ref().map(ms).unwrap_or_default(),
            quoted(&systems.join("; "))
        );
    }
    text
}

/// [`FrameTimes::parts_csv`] of `frames`.
pub fn parts_csv_of<'a>(frames: impl Iterator<Item = &'a FrameTime>) -> String {
    let mut text = String::from("frame,kind,group,name,ms,count\n");
    for frame in frames {
        for part in &frame.parts {
            let kind = format!("{:?}", part.kind);
            text += &format!("{},{kind},{},{},{:.3},{}\n", frame.frame, quoted(&part.group), quoted(&part.name), part.time.as_secs_f64() * 1000.0, part.count);
        }
    }
    text
}

/// In quotes for a CSV file, its own doubled.
fn quoted(text: &str) -> String {
    format!("\"{}\"", text.replace('"', "\"\""))
}

/// Systems below this a frame are added up as one in their schedule.
const SMALL_PART: Duration = Duration::from_micros(10);

/// The render world's systems' group.
pub const RENDER_GROUP: &str = "Render";

/// The frame's first mark: the frame before timed, with the graphics card's
/// time that came since.
fn start_frame(world: &mut World) {
    world.resource_scope(|world, mut times: Mut<FrameTimes>| {
        let gpu = world.get_resource::<DiagnosticsStore>().and_then(|store| gpu_frame(store, &mut times.gpu_at));
        if times.measuring {
            times.look_up_schedules(world);
        }
        times.start_frame(gpu);
    });
}

/// The graphics card's times of one frame.
struct GpuFrame {
    total: Duration,
    passes: Vec<(Arc<str>, Duration)>,
    triangles: Option<u64>,
}

/// The graphics card's times that came since `at` (Bevy's render diagnostics:
/// `render/<pass>/elapsed_gpu`, the passes at the top, which hold any within),
/// and when they came.
fn gpu_frame(store: &DiagnosticsStore, at: &mut Option<Instant>) -> Option<GpuFrame> {
    let top = |diagnostic: &bevy::diagnostic::Diagnostic, field: &str| {
        let path = diagnostic.path();
        let parts: Vec<&str> = path.components().collect();
        (parts.len() == 3 && parts[0] == "render" && parts[2] == field).then(|| parts[1].to_owned())
    };
    let newest = store.iter().filter(|d| top(d, "elapsed_gpu").is_some()).filter_map(|d| d.measurement().map(|m| m.time)).max()?;
    if at.is_some_and(|at| newest <= at) {
        return None;
    }
    *at = Some(newest);
    let mut frame = GpuFrame { total: Duration::ZERO, passes: Vec::new(), triangles: None };
    for diagnostic in store.iter() {
        let Some(measured) = diagnostic.measurement().filter(|m| m.time == newest) else { continue };
        if let Some(pass) = top(diagnostic, "elapsed_gpu") {
            let time = Duration::from_secs_f64(measured.value.max(0.0) / 1000.0);
            frame.total += time;
            frame.passes.push((pass.into(), time));
        } else if top(diagnostic, "clipper_invocations").is_some() {
            *frame.triangles.get_or_insert(0) += measured.value.max(0.0) as u64;
        }
    }
    Some(frame)
}

/// How many apps measure their frames' parts now ([`FrameTimes::ask_for_parts`]):
/// tests run several at once.
static MEASURING_APPS: AtomicUsize = AtomicUsize::new(0);

/// Whether frames' parts are being measured: the check engine code makes
/// before timing a part of its own ([`PartTimer`], [`add_part`]).
pub fn measuring_parts() -> bool {
    MEASURING_APPS.load(Ordering::Relaxed) > 0
}

/// Classes' and jobs' times since the frame began, by name: time, count.
type PartTimes = HashMap<String, (Duration, u32)>;
static PARTS: Mutex<Option<(PartTimes, PartTimes)>> = Mutex::new(None);

/// Adds `time` to this frame's part `name` of `kind` (a class or a job), if
/// parts are measured. Systems and the graphics card's passes are measured
/// by themselves.
pub fn add_part(kind: PartKind, name: &str, time: Duration) {
    if !measuring_parts() {
        return;
    }
    let Ok(mut parts) = PARTS.lock() else { return };
    let parts = parts.get_or_insert_with(Default::default);
    let list = match kind {
        PartKind::Class => &mut parts.0,
        PartKind::Job => &mut parts.1,
        PartKind::System | PartKind::GpuPass => return,
    };
    match list.get_mut(name) {
        Some(part) => {
            part.0 += time;
            part.1 += 1;
        }
        None => {
            list.insert(name.to_owned(), (time, 1));
        }
    }
}

fn clear_parts() {
    if let Ok(mut parts) = PARTS.lock() {
        *parts = None;
    }
    take_system_times();
}

thread_local! {
    /// How many [`PartTimer`]s are going on this thread.
    static TIMERS_GOING: Cell<u32> = const { Cell::new(0) };
}

/// Times what runs until it's dropped as a part of this frame ([`add_part`]),
/// while parts are measured: a class's events. One started while another goes
/// on the same thread is the outer one's time. Unreal: a cycle counter's scope
/// (`SCOPE_CYCLE_COUNTER`).
pub struct PartTimer {
    going: Option<(PartKind, String, Instant)>,
    counted: bool,
}

impl PartTimer {
    /// Starts timing a part of `kind` named by `name`, asked only while parts are measured.
    pub fn start(kind: PartKind, name: impl FnOnce() -> Option<String>) -> Self {
        if !measuring_parts() {
            return Self { going: None, counted: false };
        }
        let outer = TIMERS_GOING.with(|going| {
            let n = going.get();
            going.set(n + 1);
            n == 0
        });
        let going = if outer { name().map(|name| (kind, name, Instant::now())) } else { None };
        Self { going, counted: true }
    }
}

impl Drop for PartTimer {
    fn drop(&mut self) {
        if self.counted {
            TIMERS_GOING.with(|going| going.set(going.get().saturating_sub(1)));
        }
        if let Some((kind, name, started)) = self.going.take() {
            add_part(kind, &name, started.elapsed());
        }
    }
}

impl FrameTime {
    /// "frame 512 took 2310 ms: Update 2290, PostUpdate 12, ...", with the
    /// slowest systems when they're known.
    pub fn describe(&self, schedules: &[String]) -> String {
        let ms = |d: Duration| d.as_secs_f64() * 1000.0;
        let mut parts: Vec<(String, Duration)> = schedules.iter().cloned().zip(self.schedules.iter().copied()).collect();
        parts.push(("other".into(), self.other()));
        parts.sort_by(|a, b| b.1.cmp(&a.1));
        let parts: Vec<String> = parts.iter().filter(|(_, d)| ms(*d) >= 0.5).map(|(name, d)| format!("{name} {:.0}", ms(*d))).collect();
        let mut text = format!("frame {} took {:.0} ms: {}; render {:.0}", self.frame, ms(self.total), parts.join(", "), ms(self.render));
        if !self.slowest_systems.is_empty() {
            let systems: Vec<String> = self.slowest_systems.iter().map(|(name, d)| format!("{name} {:.1}", ms(*d))).collect();
            text += &format!("; slowest systems: {}", systems.join(", "));
        }
        text
    }
}

/// Where the parts of the frames written to `file` go: `times.csv`'s in
/// `times-parts.csv`.
pub fn parts_file(file: &Path) -> PathBuf {
    let stem = file.file_stem().map_or_else(|| "frames".into(), |s| s.to_string_lossy().into_owned());
    file.with_file_name(format!("{stem}-parts.csv"))
}

/// `--frame-times FILE`.
fn file_arg(args: &[String]) -> Option<PathBuf> {
    args.iter().position(|a| a == "--frame-times").and_then(|i| args.get(i + 1)).map(PathBuf::from)
}

fn write_file_at_exit(mut exits: EventReader<AppExit>, mut times: ResMut<FrameTimes>) {
    if exits.read().last().is_some() {
        times.write_file();
    }
}

impl FrameTimes {
    /// To `--frame-times`' file, once.
    fn write_file(&mut self) {
        if let Some(file) = self.file.take() {
            write(&file, &self.csv());
            if self.frames.iter().any(|f| !f.parts.is_empty()) {
                write(&parts_file(&file), &self.parts_csv());
            }
        }
    }
}

/// An exit that came after [`write_file_at_exit`] looked, in the frame's last
/// moments.
impl Drop for FrameTimes {
    fn drop(&mut self) {
        self.write_file();
        self.set_measuring(false);
    }
}

fn write(file: &Path, text: &str) {
    if let Some(folder) = file.parent().filter(|f| !f.as_os_str().is_empty()) {
        let _ = std::fs::create_dir_all(folder);
    }
    match std::fs::write(file, text) {
        Ok(()) => info!("Frame times written to {}", file.display()),
        Err(e) => warn!("Couldn't write the frame times to {}: {e}", file.display()),
    }
}

/// The render world's frame, from its first set to after its last.
#[derive(Clone, Default)]
struct RenderClock(Arc<Mutex<(Option<Instant>, Duration)>>);

impl RenderClock {
    fn start(&self) {
        if let Ok(mut clock) = self.0.lock() {
            clock.0 = Some(Instant::now());
        }
    }

    fn end(&self) {
        if let Ok(mut clock) = self.0.lock() {
            if let Some(started) = clock.0.take() {
                clock.1 = started.elapsed();
            }
        }
    }

    fn last(&self) -> Duration {
        self.0.lock().map_or(Duration::ZERO, |clock| clock.1)
    }
}

/// Time spent in each system since last taken, and how many times it ran, from
/// Bevy's tracing spans.
static SYSTEM_TIMES: Mutex<Option<HashMap<Arc<str>, (Duration, u32)>>> = Mutex::new(None);

/// Every system's time since last called, and starts again.
fn take_system_times() -> Vec<(Arc<str>, (Duration, u32))> {
    let Ok(mut times) = SYSTEM_TIMES.lock() else { return Vec::new() };
    let Some(times) = times.as_mut().filter(|t| !t.is_empty()) else { return Vec::new() };
    times.drain().collect()
}

/// For [`bevy::log::LogPlugin::custom_layer`]: adds up how long each system
/// runs while parts are measured, from the spans Bevy makes around them in
/// builds with its tracing (the engine's `profiler` feature); without, there
/// are none and it does nothing. Unmeasured, a system's span costs it one
/// check of a flag here (and more in Bevy's own log layers: see the module).
pub fn system_times_layer(_app: &mut App) -> Option<BoxedLayer> {
    Some(Box::new(SystemSpans))
}

struct SystemSpans;

/// A system's name and when it was entered, kept on its span.
struct Entered(Arc<str>, Option<Instant>);

struct NameField(Option<String>);

impl Visit for NameField {
    fn record_str(&mut self, field: &Field, value: &str) {
        if field.name() == "name" {
            self.0 = Some(value.to_owned());
        }
    }

    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        if field.name() == "name" {
            self.0 = Some(format!("{value:?}").trim_matches('"').to_owned());
        }
    }
}

impl<S: Subscriber + for<'a> LookupSpan<'a>> Layer<S> for SystemSpans {
    fn on_new_span(&self, attributes: &Attributes<'_>, id: &Id, ctx: Context<'_, S>) {
        if attributes.metadata().name() != "system" {
            return;
        }
        let mut name = NameField(None);
        attributes.record(&mut name);
        if let (Some(name), Some(span)) = (name.0, ctx.span(id)) {
            span.extensions_mut().insert(Entered(name.into(), None));
        }
    }

    fn on_enter(&self, id: &Id, ctx: Context<'_, S>) {
        if !measuring_parts() {
            return;
        }
        if let Some(span) = ctx.span(id) {
            if let Some(entered) = span.extensions_mut().get_mut::<Entered>() {
                entered.1 = Some(Instant::now());
            }
        }
    }

    fn on_exit(&self, id: &Id, ctx: Context<'_, S>) {
        if !measuring_parts() {
            return;
        }
        let Some(span) = ctx.span(id) else { return };
        let mut extensions = span.extensions_mut();
        let Some(Entered(name, Some(at))) = extensions.get_mut::<Entered>().map(|e| Entered(e.0.clone(), e.1.take())) else {
            return;
        };
        let took = at.elapsed();
        if let Ok(mut times) = SYSTEM_TIMES.lock() {
            let system = times.get_or_insert_with(HashMap::new).entry(name).or_default();
            system.0 += took;
            system.1 += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app() -> App {
        let mut app = App::new();
        app.add_plugins(FrameTimingPlugin);
        app.finish();
        app
    }

    #[test]
    fn each_frame_is_timed_by_schedule() {
        let mut app = app();
        app.add_systems(Update, || std::thread::sleep(Duration::from_millis(30)));
        for _ in 0..3 {
            app.update();
        }
        let times = app.world().resource::<FrameTimes>();
        assert_eq!(times.frames.len(), 2, "the third is still going");
        let update = times.schedules.iter().position(|s| s == "Update").unwrap();
        let first = times.schedules.iter().position(|s| s == "First").unwrap();
        let frame = times.last().unwrap();
        assert!(frame.schedules[update] >= Duration::from_millis(30), "{frame:?}");
        assert!(frame.schedules[first] < Duration::from_millis(30), "{frame:?}");
        assert!(frame.total >= frame.schedules[update], "{frame:?}");
        assert_eq!(frame.frame, 2);
    }

    #[test]
    fn a_slow_frame_is_a_hitch_and_the_csv_has_every_frame() {
        let mut app = app();
        app.world_mut().resource_mut::<FrameTimes>().hitch = Duration::from_millis(20);
        app.add_systems(PostUpdate, |mut n: Local<u32>| {
            *n += 1;
            if *n == 2 {
                std::thread::sleep(Duration::from_millis(40));
            }
        });
        for _ in 0..4 {
            app.update();
        }
        let times = app.world().resource::<FrameTimes>();
        let worst = times.worst().unwrap();
        assert_eq!(worst.frame, 2);
        let said = worst.describe(&times.schedules);
        assert!(said.starts_with("frame 2 took "), "{said}");
        assert!(said.contains(": PostUpdate "), "the slowest first (its 40 ms sleep, longer on a busy machine): {said}");
        let csv = times.csv();
        assert!(csv.starts_with("frame,total,First,PreUpdate,"), "{csv}");
        assert_eq!(csv.lines().count(), 1 + 3);
    }

    #[test]
    fn marks_cost_next_to_nothing() {
        let app = app();
        let order = &app.world().resource::<MainScheduleOrder>().labels;
        let marks: Vec<_> = order.iter().filter(|l| format!("{l:?}").starts_with("Mark(")).collect();
        assert_eq!(marks.len(), app.world().resource::<FrameTimes>().schedules.len() + 1);
        let schedules = app.world().resource::<Schedules>();
        for mark in marks {
            assert_eq!(schedules.get(*mark).unwrap().get_executor_kind(), ExecutorKind::SingleThreaded, "{mark:?}");
        }
    }

    #[test]
    #[ignore = "a measurement, not a check: cargo test -- --ignored --nocapture"]
    fn what_the_marks_cost() {
        let frames = 20_000;
        let time = |timed: bool| {
            let mut app = App::new();
            app.add_plugins(MinimalPlugins);
            if timed {
                app.add_plugins(FrameTimingPlugin);
            }
            app.finish();
            let start = Instant::now();
            for _ in 0..frames {
                app.update();
            }
            start.elapsed().as_secs_f64() * 1e6 / frames as f64
        };
        let (without, with) = (time(false), time(true));
        println!("a frame: {without:.2} µs without the marks, {with:.2} µs with ({:.2} µs more)", with - without);
    }

    #[test]
    fn parts_are_measured_only_while_a_tool_asks_for_them() {
        let mut app = app();
        fn door_ticks() {
            let _timed = PartTimer::start(PartKind::Class, || Some("Timed Door".into()));
            // Inside another: the outer one's time.
            let _inner = PartTimer::start(PartKind::Class, || Some("Timed Inner".into()));
            std::thread::sleep(Duration::from_millis(2));
        }
        fn a_job_ends() {
            add_part(PartKind::Job, "Timed job", Duration::from_millis(40));
        }
        let layer = system_times_layer(&mut app).unwrap();
        let subscriber = bevy::log::tracing_subscriber::layer::SubscriberExt::with(bevy::log::tracing_subscriber::Registry::default(), layer);
        tracing::subscriber::with_default(subscriber, || {
            // Their spans are made as they're added, with the log there.
            app.add_systems(Update, (door_ticks, a_job_ends));
            for _ in 0..3 {
                app.update();
            }
            assert!(!app.world().resource::<FrameTimes>().measures_parts());
            assert!(app.world().resource::<FrameTimes>().frames.iter().all(|f| f.parts.is_empty()), "nobody asked");
            for _ in 0..3 {
                app.world_mut().resource_mut::<FrameTimes>().ask_for_parts();
                app.update();
            }
            assert!(app.world().resource::<FrameTimes>().measures_parts());
            let times = app.world().resource::<FrameTimes>();
            let frame = times.last().unwrap();
            let part = |kind: PartKind, name: &str| frame.parts.iter().find(|p| p.kind == kind && p.name.contains(name)).cloned();
            let door = part(PartKind::Class, "Timed Door").unwrap_or_else(|| panic!("{:?}", frame.parts));
            assert!(door.time >= Duration::from_millis(2) && door.count == 1, "{door:?}");
            assert!(part(PartKind::Class, "Timed Inner").is_none(), "counted in the outer one");
            assert_eq!(part(PartKind::Job, "Timed job").map(|p| (p.time, p.count)), Some((Duration::from_millis(40), 1)));
            if cfg!(feature = "profiler") {
                let system = part(PartKind::System, "door_ticks").unwrap_or_else(|| panic!("{:?}", frame.parts));
                assert_eq!(&*system.group, "Update", "its schedule");
                assert!(system.time >= Duration::from_millis(2));
                assert!(!frame.slowest_systems.is_empty());
            }
            // Not asked again: the frame after, no more.
            app.update();
            app.update();
            let times = app.world().resource::<FrameTimes>();
            assert!(!times.measures_parts() && times.last().unwrap().parts.is_empty());
        });
    }

    #[test]
    fn the_graphics_cards_time_is_its_top_passes_new_since_last() {
        use bevy::diagnostic::{Diagnostic, DiagnosticMeasurement, DiagnosticPath};
        let mut store = DiagnosticsStore::default();
        let now = Instant::now();
        let mut measure = |path: &str, value: f64, time: Instant| {
            let path = DiagnosticPath::new(path.to_owned());
            if store.get(&path).is_none() {
                store.add(Diagnostic::new(path.clone()));
            }
            store.get_mut(&path).unwrap().add_measurement(DiagnosticMeasurement { time, value });
        };
        measure("render/main_opaque_pass_3d/elapsed_gpu", 2.0, now);
        measure("render/main_opaque_pass_3d/clipper_invocations", 300.0, now);
        measure("render/shadows/elapsed_gpu", 1.0, now);
        measure("render/shadows/clipper_invocations", 100.0, now);
        measure("render/main_opaque_pass_3d/inner/elapsed_gpu", 1.5, now);
        measure("render/main_opaque_pass_3d/elapsed_cpu", 9.0, now);
        measure("render/old_pass/elapsed_gpu", 5.0, now - Duration::from_secs(1));
        let mut at = None;
        let frame = gpu_frame(&store, &mut at).unwrap();
        assert_eq!(frame.total, Duration::from_millis(3), "the top passes of the newest frame only");
        assert_eq!(frame.triangles, Some(400));
        assert_eq!(frame.passes.len(), 2);
        assert!(gpu_frame(&store, &mut at).is_none(), "nothing new since");
    }

    #[test]
    fn parts_are_written_with_their_names_in_quotes() {
        let mut times = FrameTimes::default();
        let part = |kind, group: &str, name: &str| TimedPart { kind, group: group.into(), name: name.into(), time: Duration::from_micros(1500), count: 2 };
        times.frames.push_back(FrameTime {
            frame: 7,
            gpu: Some(Duration::from_millis(3)),
            parts: vec![part(PartKind::System, "Update", "a::b<(A, B)>"), part(PartKind::Class, "", "Door \"main\"")],
            ..default()
        });
        let csv = times.parts_csv();
        assert_eq!(csv, "frame,kind,group,name,ms,count\n7,System,\"Update\",\"a::b<(A, B)>\",1.500,2\n7,Class,\"\",\"Door \"\"main\"\"\",1.500,2\n");
        assert!(times.csv().lines().nth(1).unwrap().ends_with(",3.00,\"\""), "{}", times.csv());
        assert_eq!(parts_file(Path::new("out/t.csv")), PathBuf::from("out/t-parts.csv"));
    }

    #[test]
    #[ignore = "a measurement, not a check: cargo test -- --ignored --nocapture"]
    fn what_system_spans_cost() {
        use bevy::log::tracing_subscriber::{fmt, layer::SubscriberExt, EnvFilter, Registry};
        let (frames, systems) = (5_000, 500);
        let make = || {
            let mut app = App::new();
            app.add_plugins((MinimalPlugins, FrameTimingPlugin));
            for _ in 0..systems {
                app.add_systems(Update, || {});
            }
            app.finish();
            app
        };
        let time = |app: &mut App| {
            app.update();
            let start = Instant::now();
            for _ in 0..frames {
                app.update();
            }
            start.elapsed().as_secs_f64() * 1e6 / frames as f64
        };
        // No log: Bevy's spans are made empty, as in a build without them.
        let without = time(&mut make());
        // The log as the engine has it: a filter, its lines written, these layers.
        let mut bare = App::new();
        let layer = system_times_layer(&mut bare).unwrap();
        let subscriber = Registry::default().with(layer).with(EnvFilter::new("info")).with(fmt::Layer::default().with_writer(std::io::sink));
        let (spans, measured) = tracing::subscriber::with_default(subscriber, || {
            let mut app = make();
            let spans = time(&mut app);
            app.world_mut().resource_mut::<FrameTimes>().parts_always = true;
            (spans, time(&mut app))
        });
        println!(
            "{systems} systems, a frame: {without:.1} µs without spans, {spans:.1} µs with ({:.0} ns a system), {measured:.1} µs measured ({:.0} ns a system)",
            (spans - without) * 1000.0 / systems as f64,
            (measured - without) * 1000.0 / systems as f64
        );
    }

    #[test]
    fn frames_are_written_only_when_asked() {
        let args = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(file_arg(&args(&["editor", "--frame-times", "out/t.csv"])), Some(PathBuf::from("out/t.csv")));
        assert_eq!(file_arg(&args(&["editor", "--screenshot", "a.png"])), None);
    }
}
