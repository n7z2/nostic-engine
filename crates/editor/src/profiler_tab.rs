//! The Profiler tab (Window > Profiler): the last seconds of frames as bars,
//! freezes marked, and the frame chosen broken down: the game's schedules with
//! their systems, the render world's, the graphics card's passes, the game
//! classes' events and ticks, the engine's jobs. Paused, it holds what it shows;
//! Save writes that to a file (`.editor/Profiles/`). Unreal: Unreal Insights'
//! frames track and timing view, simply, in a tab of the editor.
//!
//! The numbers are the engine's ([`FrameTimes`]): this editor and a game played
//! in it. Parts (systems, classes, jobs, passes) are measured only while the tab
//! is shown ([`FrameTimes::ask_for_parts`]); a game in its own program measures
//! them with `--profile`, written out with `--frame-times`.

use std::{
    collections::{BTreeMap, HashSet},
    path::PathBuf,
    time::Duration,
};

use bevy::prelude::*;
use bevy_egui::egui;
use nos_engine::frame_timing::{csv_of, parts_csv_of, parts_file, FrameTime, FrameTimes, PartKind, TimedPart, RENDER_GROUP};

use crate::theme::{self, icons};

/// What the Profiler tab shows.
#[derive(Resource, Default)]
pub struct ProfilerView {
    /// The frames held while paused; none while it follows the frames.
    held: Option<Held>,
    /// The frame broken down (its number); the slowest shown if none.
    chosen: Option<u64>,
    /// The rows opened in the breakdown, by their path ("Game/Update").
    open: HashSet<String>,
    /// Where the last frames were saved.
    saved: Option<PathBuf>,
    /// `--profiler-pause`: paused at this frame of the run, the slowest chosen.
    pause_at: Option<u64>,
}

/// Frames held, as they were.
struct Held {
    schedules: Vec<String>,
    frames: Vec<FrameTime>,
}

impl ProfilerView {
    /// For pictures: `--profiler-pause 300` pauses at the run's frame 300 with
    /// the slowest frame chosen; `--profiler-open "Game,Game/Update,Classes"`
    /// opens those rows.
    pub fn from_args(args: &[String]) -> Self {
        let after = |flag: &str| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).cloned();
        let mut view = Self { pause_at: after("--profiler-pause").and_then(|v| v.parse().ok()), ..default() };
        if let Some(rows) = after("--profiler-open") {
            view.open = rows.split(',').map(|r| r.trim().to_owned()).filter(|r| !r.is_empty()).collect();
        }
        view
    }

    /// Holds `frames` as they are, and stops following.
    fn pause(&mut self, times: &FrameTimes) {
        self.held = Some(Held { schedules: times.schedules.clone(), frames: times.frames.iter().cloned().collect() });
    }
}

/// Frames this slow are the green ones; up to [`nos_engine::console::SLOW_MS`] amber.
const AIM_MS: f32 = 1000.0 / 60.0;
const GRAPH_HEIGHT: f32 = 120.0;
const ROW_HEIGHT: f32 = 19.0;

/// The Profiler tab.
pub fn profiler_tab(ui: &mut egui::Ui, world: &mut World) {
    world.resource_scope(|world, mut view: Mut<ProfilerView>| {
        let Some(mut times) = world.get_resource_mut::<FrameTimes>() else {
            ui.label("Frames aren't timed in this program.");
            return;
        };
        // Parts measured while the tab is shown, not a frame longer.
        times.ask_for_parts();
        let times = world.resource::<FrameTimes>();
        let frame_now = times.frames.back().map_or(0, |f| f.frame);
        if view.pause_at.is_some_and(|at| frame_now >= at) && view.held.is_none() {
            view.pause_at = None;
            view.pause(times);
            view.chosen = slowest(&view.held.as_ref().map_or(Vec::new(), |h| h.frames.iter().collect()));
        }
        draw_tab(ui, &mut view, times);
    });
}

/// The frame with the longest time.
fn slowest(frames: &[&FrameTime]) -> Option<u64> {
    frames.iter().max_by_key(|f| f.total).map(|f| f.frame)
}

fn draw_tab(ui: &mut egui::Ui, view: &mut ProfilerView, times: &FrameTimes) {
    let hitch = times.hitch;
    let ProfilerView { held, chosen, open, saved, .. } = view;
    let paused = held.is_some();
    let (schedules, frames): (&[String], Vec<&FrameTime>) = match held.as_ref() {
        Some(held) => (&held.schedules, held.frames.iter().collect()),
        None => (&times.schedules, times.frames.iter().collect()),
    };
    ui.add_space(4.0);
    let mut pause = None;
    let mut save = false;
    ui.horizontal(|ui| {
        ui.add_space(6.0);
        let (icon, text, hint) = if paused {
            (icons::PLAY, "Resume", "Follows the frames again")
        } else {
            (icons::PAUSE, "Pause", "Holds the frames shown, to look at them (clicking a frame does too)")
        };
        if ui.button(format!("{icon}  {text}")).on_hover_text(hint).clicked() {
            pause = Some(!paused);
        }
        if ui
            .add_enabled(!frames.is_empty(), egui::Button::new(format!("{}  Save", icons::FLOPPY_DISK)))
            .on_hover_text("Writes the frames shown to a file in .editor/Profiles: their times, and their parts beside it")
            .clicked()
        {
            save = true;
        }
        ui.separator();
        let seconds: f32 = frames.iter().map(|f| f.total.as_secs_f32()).sum();
        let freezes = frames.iter().filter(|f| f.total > hitch).count();
        let worst = frames.iter().map(|f| f.total).max().unwrap_or_default();
        let average = if frames.is_empty() { 0.0 } else { seconds * 1000.0 / frames.len() as f32 };
        let summary = format!(
            "{} frames, {seconds:.1} s: {average:.1} ms each, the slowest {:.1} ms, {freezes} {}",
            frames.len(),
            ms(worst),
            if freezes == 1 { "freeze" } else { "freezes" }
        );
        ui.label(egui::RichText::new(summary).color(theme::TEXT_DIM));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add_space(6.0);
            let state = if paused { "Paused" } else { "Live" };
            ui.label(egui::RichText::new(state).color(if paused { theme::ACCENT } else { theme::GOOD }))
                .on_hover_text(format!("A freeze is a frame over {:.0} ms. Measures this editor and a game played in it", ms(hitch)));
        });
    });
    ui.add_space(4.0);
    if save {
        *saved = save_frames(schedules, &frames);
    }
    if let Some(saved) = saved.as_ref() {
        ui.horizontal(|ui| {
            ui.add_space(6.0);
            ui.label(egui::RichText::new(format!("Saved to {}", saved.display())).color(theme::TEXT_DIM).small());
        });
    }
    let mut clicked = None;
    if pause.is_none() {
        // The frames as bars.
        clicked = draw_graph(ui, &frames, *chosen, hitch);
        ui.add_space(6.0);
        ui.separator();
        // The frame chosen, broken down; the slowest if none is.
        let shown = chosen.and_then(|n| frames.iter().find(|f| f.frame == n)).or_else(|| frames.iter().max_by_key(|f| f.total));
        match shown {
            Some(frame) => {
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    draw_breakdown(ui, open, frame, schedules, chosen.is_none());
                });
            }
            None => {
                ui.label(egui::RichText::new("No frames yet").color(theme::TEXT_DIM));
            }
        }
    }
    // A frame clicked holds them, as Pause does.
    match (pause, clicked) {
        (Some(true), _) | (None, Some(_)) if held.is_none() => {
            *held = Some(Held { schedules: times.schedules.clone(), frames: times.frames.iter().cloned().collect() });
        }
        (Some(false), _) => {
            *held = None;
            *chosen = None;
        }
        _ => {}
    }
    if clicked.is_some() {
        *chosen = clicked;
    }
}

/// The bars, newest on the right, as many as fit: gives the frame clicked.
fn draw_graph(ui: &mut egui::Ui, frames: &[&FrameTime], chosen: Option<u64>, hitch: Duration) -> Option<u64> {
    let width = ui.available_width() - 12.0;
    let (rect, response) = ui.allocate_exact_size(egui::vec2(ui.available_width(), GRAPH_HEIGHT), egui::Sense::click());
    let rect = rect.shrink2(egui::vec2(6.0, 0.0));
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 3.0, theme::BG_SECTION);
    // Thinner to fit them all, down to a point each.
    let bar = (width / frames.len().max(1) as f32).clamp(1.0, 4.0);
    let fit = ((width / bar).floor() as usize).max(1);
    let shown = &frames[frames.len().saturating_sub(fit)..];
    // Up to the slowest shown, from 50 ms, at most the freeze's time and half again.
    let top_ms = shown.iter().map(|f| ms(f.total)).fold(50.0f32, f32::max).min(ms(hitch) * 1.5);
    let y_of = |ms: f32| rect.bottom() - (ms / top_ms).min(1.0) * (rect.height() - 4.0);
    for (line, name) in [(AIM_MS, "60 FPS"), (nos_engine::console::SLOW_MS, "30 FPS")] {
        let y = y_of(line);
        painter.hline(rect.x_range(), y, egui::Stroke::new(1.0_f32, theme::BG_HOVER));
        painter.text(egui::pos2(rect.left() + 4.0, y - 1.0), egui::Align2::LEFT_BOTTOM, name, egui::FontId::proportional(10.0), theme::TEXT_DIM);
    }
    let left = rect.right() - shown.len() as f32 * bar;
    let mut hovered = None;
    for (i, frame) in shown.iter().enumerate() {
        let x = left + i as f32 * bar;
        let took = ms(frame.total);
        let colour = if frame.total > hitch {
            theme::STOP
        } else if took > nos_engine::console::SLOW_MS {
            theme::ACCENT
        } else if took > AIM_MS * 1.05 {
            theme::ACCENT_FILL
        } else {
            theme::GOOD.gamma_multiply(0.7)
        };
        let gap = if bar >= 2.0 { 1.0 } else { 0.0 };
        let bar_rect = egui::Rect::from_min_max(egui::pos2(x, y_of(took)), egui::pos2(x + bar - gap, rect.bottom()));
        painter.rect_filled(bar_rect, 0.0, colour);
        if frame.total > hitch {
            // A freeze: marked over its bar.
            let tip = egui::pos2(x + bar / 2.0, rect.top() + 9.0);
            painter.add(egui::Shape::convex_polygon(
                vec![tip, tip + egui::vec2(-4.0, -7.0), tip + egui::vec2(4.0, -7.0)],
                theme::STOP,
                egui::Stroke::NONE,
            ));
        }
        if Some(frame.frame) == chosen {
            painter.rect_stroke(bar_rect.expand(1.0), 0.0, egui::Stroke::new(1.5_f32, theme::ACCENT_LIGHT), egui::StrokeKind::Outside);
        }
        if response.hover_pos().is_some_and(|at| at.x >= x && at.x < x + bar) {
            hovered = Some(frame);
        }
    }
    if let Some(frame) = hovered {
        let response = response.clone().on_hover_text(format!("Frame {}: {:.1} ms", frame.frame, ms(frame.total)));
        if response.clicked() {
            return Some(frame.frame);
        }
    }
    None
}

/// One row of the breakdown: what, its time and share of the frame, how many
/// times; gives whether it was clicked.
struct Row<'a> {
    depth: usize,
    name: &'a str,
    /// Dim, after the name: a system's crate.
    note: &'a str,
    time: Duration,
    count: Option<u32>,
    /// Opens: whether it's open now.
    opens: Option<bool>,
}

fn draw_row(ui: &mut egui::Ui, row: Row, frame: Duration) -> bool {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(ui.available_width(), ROW_HEIGHT), egui::Sense::click());
    let painter = ui.painter_at(rect);
    if response.hovered() {
        painter.rect_filled(rect, 2.0, theme::BG_HOVER);
    }
    let share = if frame.is_zero() { 0.0 } else { (row.time.as_secs_f32() / frame.as_secs_f32()).clamp(0.0, 1.0) };
    let columns = 190.0;
    let bar_room = (rect.width() - columns - 8.0).max(0.0);
    let bar = egui::Rect::from_min_size(rect.left_top() + egui::vec2(4.0, 3.0), egui::vec2(bar_room * share, rect.height() - 6.0));
    painter.rect_filled(bar, 2.0, theme::ACCENT_FILL.gamma_multiply(0.45));
    let mut x = rect.left() + 8.0 + row.depth as f32 * theme::INDENT;
    let mid = rect.center().y;
    let font = egui::FontId::proportional(12.5);
    if let Some(open) = row.opens {
        let arrow = if open { icons::CARET_DOWN } else { icons::CARET_RIGHT };
        painter.text(egui::pos2(x, mid), egui::Align2::LEFT_CENTER, arrow, egui::FontId::proportional(11.0), theme::TEXT_DIM);
    }
    x += 14.0;
    let name = painter.text(egui::pos2(x, mid), egui::Align2::LEFT_CENTER, row.name, font.clone(), theme::TEXT);
    if !row.note.is_empty() {
        painter.text(egui::pos2(name.right() + 6.0, mid), egui::Align2::LEFT_CENTER, row.note, egui::FontId::proportional(11.0), theme::TEXT_DIM);
    }
    let right = rect.right() - 8.0;
    let mono = egui::FontId::monospace(12.0);
    painter.text(egui::pos2(right - 120.0, mid), egui::Align2::RIGHT_CENTER, format!("{:.2} ms", ms(row.time)), mono.clone(), theme::TEXT);
    painter.text(egui::pos2(right - 52.0, mid), egui::Align2::RIGHT_CENTER, format!("{:.0}%", share * 100.0), mono.clone(), theme::TEXT_DIM);
    if let Some(count) = row.count {
        painter.text(egui::pos2(right, mid), egui::Align2::RIGHT_CENTER, format!("×{count}"), mono, theme::TEXT_DIM);
    }
    response.clicked() && row.opens.is_some()
}

/// The frame's time by what it went on.
fn draw_breakdown(ui: &mut egui::Ui, open_rows: &mut HashSet<String>, frame: &FrameTime, schedules: &[String], slowest: bool) {
    ui.add_space(2.0);
    ui.horizontal(|ui| {
        ui.add_space(8.0);
        let which = if slowest { "the slowest shown (click a bar for another)" } else { "chosen" };
        ui.label(egui::RichText::new(format!("Frame {}: {:.2} ms", frame.frame, ms(frame.total))).strong());
        ui.label(egui::RichText::new(which).color(theme::TEXT_DIM));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add_space(8.0);
            ui.label(egui::RichText::new("Time        Share      Calls").monospace().small().color(theme::TEXT_DIM));
        });
    });
    let total = frame.total;
    let toggle = |open_rows: &mut HashSet<String>, path: &str| {
        if !open_rows.remove(path) {
            open_rows.insert(path.to_owned());
        }
    };
    let measured = !frame.parts.is_empty();
    let systems = |group: &str| -> Vec<&TimedPart> { frame.parts.iter().filter(|p| p.kind == PartKind::System && &*p.group == group).collect() };
    let any_systems = frame.parts.iter().any(|p| p.kind == PartKind::System);

    // The game's schedules, with their systems.
    let game: Duration = frame.schedules.iter().sum();
    let open = open_rows.contains("Game");
    if draw_row(ui, Row { depth: 0, name: "Game", note: "the game world's schedules", time: game, count: None, opens: Some(open) }, total) {
        toggle(open_rows, "Game");
    }
    if open {
        let mut by_time: Vec<(&String, Duration)> = schedules.iter().zip(frame.schedules.iter().copied()).collect();
        by_time.sort_by(|a, b| b.1.cmp(&a.1));
        for (schedule, time) in by_time {
            let path = format!("Game/{schedule}");
            // A schedule's systems, with those of the schedules it runs (the fixed-time ones in RunFixedMainLoop).
            let mut inside = systems(schedule);
            if schedule == "RunFixedMainLoop" {
                for group in ["FixedFirst", "FixedPreUpdate", "FixedUpdate", "FixedPostUpdate", "FixedLast"] {
                    inside.extend(systems(group));
                }
            }
            let opens = (!inside.is_empty()).then(|| open_rows.contains(&path));
            if draw_row(ui, Row { depth: 1, name: schedule, note: "", time, count: None, opens }, total) {
                toggle(open_rows, &path);
            }
            if opens == Some(true) {
                draw_systems(ui, &mut inside, 2, total);
            }
        }
        // States' schedules and others the main ones run.
        let named: HashSet<&str> = schedules.iter().map(String::as_str).collect();
        let mut others: BTreeMap<&str, Vec<&TimedPart>> = BTreeMap::new();
        for part in frame.parts.iter().filter(|p| p.kind == PartKind::System) {
            let group = &*part.group;
            if !named.contains(group) && group != RENDER_GROUP && !group.starts_with("Fixed") {
                others.entry(group).or_default().push(part);
            }
        }
        for (group, mut parts) in others {
            let path = format!("Game/{group}");
            let time = parts.iter().map(|p| p.time).sum();
            let open = open_rows.contains(&path);
            if draw_row(ui, Row { depth: 1, name: group, note: "run by another", time, count: None, opens: Some(open) }, total) {
                toggle(open_rows, &path);
            }
            if open {
                draw_systems(ui, &mut parts, 2, total);
            }
        }
        draw_row(ui, Row { depth: 1, name: "Between schedules", note: "waiting for the drawing and the window", time: frame.other(), count: None, opens: None }, total);
    }

    // The render world.
    let mut render = systems(RENDER_GROUP);
    let open = open_rows.contains("Draw");
    let opens = (!render.is_empty()).then_some(open);
    if draw_row(ui, Row { depth: 0, name: "Draw", note: "the render world, beside the next frame", time: frame.render, count: None, opens }, total) {
        toggle(open_rows, "Draw");
    }
    if opens == Some(true) {
        draw_systems(ui, &mut render, 1, total);
    }

    // The graphics card.
    if let Some(gpu) = frame.gpu {
        let passes: Vec<&TimedPart> = frame.parts.iter().filter(|p| p.kind == PartKind::GpuPass).collect();
        let open = open_rows.contains("GPU");
        let opens = (!passes.is_empty()).then_some(open);
        if draw_row(ui, Row { depth: 0, name: "GPU", note: "the graphics card's passes, a few frames late", time: gpu, count: None, opens }, total) {
            toggle(open_rows, "GPU");
        }
        if opens == Some(true) {
            for pass in passes {
                draw_row(ui, Row { depth: 1, name: &pass.name, note: "", time: pass.time, count: None, opens: None }, total);
            }
        }
    }

    // Game classes, and the engine's jobs.
    for (kind, name, note) in [
        (PartKind::Class, "Classes", "game classes' events and ticks (in Update)"),
        (PartKind::Job, "Jobs", "ended since the frame before, mostly on other threads"),
    ] {
        let parts: Vec<&TimedPart> = frame.parts.iter().filter(|p| p.kind == kind).collect();
        if parts.is_empty() {
            continue;
        }
        let open = open_rows.contains(name);
        let time = parts.iter().map(|p| p.time).sum();
        if draw_row(ui, Row { depth: 0, name, note, time, count: None, opens: Some(open) }, total) {
            toggle(open_rows, name);
        }
        if open {
            for part in parts {
                draw_row(ui, Row { depth: 1, name: &part.name, note: "", time: part.time, count: Some(part.count), opens: None }, total);
            }
        }
    }
    ui.add_space(6.0);
    let note = if !measured {
        Some("Its systems, classes and jobs weren't measured: they are while this tab is shown")
    } else if !any_systems {
        Some("Systems aren't measured in this build: build with --features nos_engine/profiler to see them")
    } else {
        None
    };
    if let Some(note) = note {
        ui.horizontal(|ui| {
            ui.add_space(8.0);
            ui.label(egui::RichText::new(note).color(theme::TEXT_DIM));
        });
    }
}

/// Systems, slowest first, each with its crate beside it.
fn draw_systems(ui: &mut egui::Ui, systems: &mut [&TimedPart], depth: usize, total: Duration) {
    systems.sort_by(|a, b| b.time.cmp(&a.time));
    for system in systems.iter() {
        let (name, from) = short_name(&system.name);
        draw_row(ui, Row { depth, name: &name, note: from, time: system.time, count: Some(system.count), opens: None }, total);
    }
}

/// A system's name without its path and types, and its crate:
/// `bevy_render::view::check_visibility<A>` is `check_visibility` of `bevy_render`.
pub fn short_name(full: &str) -> (String, &str) {
    let plain = full.split('<').next().unwrap_or(full);
    let from = plain.split("::").next().filter(|first| *first != plain).unwrap_or("");
    let mut parts: Vec<&str> = plain.split("::").filter(|p| !p.is_empty()).collect();
    let mut name = parts.pop().unwrap_or(plain).to_owned();
    // A closure's: with the function it's in.
    if name.starts_with("{{") {
        if let Some(function) = parts.pop() {
            name = format!("{function}::{name}");
        }
    }
    (name, from)
}

fn ms(time: Duration) -> f32 {
    time.as_secs_f32() * 1000.0
}

/// Writes `frames` to `.editor/Profiles/frames-<time>.csv` and their parts beside it.
fn save_frames(schedules: &[String], frames: &[&FrameTime]) -> Option<PathBuf> {
    let folder = crate::ui::editor_dir().join("Profiles");
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let file = folder.join(format!("frames-{stamp}.csv"));
    let written = std::fs::create_dir_all(&folder)
        .and_then(|_| std::fs::write(&file, csv_of(schedules, frames.iter().copied())))
        .and_then(|_| std::fs::write(parts_file(&file), parts_csv_of(frames.iter().copied())));
    match written {
        Ok(()) => {
            info!("Profiler: {} frames saved to {}", frames.len(), file.display());
            Some(file)
        }
        Err(e) => {
            warn!("Profiler: couldn't save the frames to {}: {e}", file.display());
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn systems_are_shown_by_their_own_name_and_crate() {
        assert_eq!(short_name("bevy_render::view::visibility::check_visibility<bevy_render::view::Foo>"), ("check_visibility".into(), "bevy_render"));
        assert_eq!(short_name("nos_engine::frame_timing::FrameTimingPlugin::finish::{{closure}}"), ("finish::{{closure}}".into(), "nos_engine"));
        assert_eq!(short_name("12 smaller ones"), ("12 smaller ones".into(), ""));
    }

    #[test]
    fn the_tab_asks_for_parts_and_pauses_at_its_frame_with_the_slowest_chosen() {
        let mut app = App::new();
        app.insert_resource(FrameTimes::default());
        let mut view = ProfilerView::from_args(&["editor".into(), "--profiler-pause".into(), "3".into(), "--profiler-open".into(), "Game, Classes".into()]);
        assert_eq!(view.open, HashSet::from(["Game".to_owned(), "Classes".to_owned()]));
        {
            let mut times = app.world_mut().resource_mut::<FrameTimes>();
            for (n, ms) in [(1, 10), (2, 40), (3, 12)] {
                times.frames.push_back(FrameTime { frame: n, total: Duration::from_millis(ms), ..default() });
            }
        }
        app.insert_resource(std::mem::take(&mut view));
        let ctx = egui::Context::default();
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| profiler_tab(ui, app.world_mut()));
        });
        let view = app.world().resource::<ProfilerView>();
        assert_eq!(view.held.as_ref().map(|h| h.frames.len()), Some(3), "held at frame 3");
        assert_eq!(view.chosen, Some(2), "the slowest chosen");
    }
}
