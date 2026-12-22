//! Notifications as Unreal 5.8's toasts (`SNotificationItem`, made from an
//! `FNotificationInfo`): a box in the bottom right corner, above the status bar,
//! with a text, an optional sub-text and a state: none (information), pending
//! (a spinner, Unreal's throbber), success (a green tick) or fail (a red cross).
//! A toast fades in, stays a while and fades out; a pending one stays until its
//! work ends and it turns into success or fail, then fades out. Newer toasts
//! come in at the bottom and push older ones up.
//!
//! They show what the editor used to write on the status bar: saved, building
//! lighting / built, what went wrong.
//!
//! Drawn with a painter on egui's **Tooltip** layer, with no widgets: they take
//! no clicks and no keys, so the viewport and panels under them work as if they
//! weren't there, and they never count as an open menu (`menu::menus_open` looks
//! at the Foreground layer only). Unlike Unreal's, they have no buttons or links
//! and pointing at one doesn't keep it.

use bevy::prelude::*;
use bevy_egui::{egui, EguiContexts};
use nos_engine::{
    actor::cpp::{CppGameError, CppGameLibraries, CppGameLibrary, CppHotReload, CppHotReloadReport, CppReloadOutcome},
    bake::LightingBuild,
    lightmap::{LightmapBuild, LightmapReport},
    prelude::*,
};

use crate::{
    theme::{self, icons},
    ui::{EditorState, STATUS_BAR_HEIGHT},
};

/// Seconds to fade in (Unreal's `FadeInDuration`).
pub const FADE_IN: f64 = 0.5;
/// Seconds to fade out (Unreal's `FadeOutDuration`).
pub const FADE_OUT: f64 = 2.0;
/// Seconds an information or success toast stays before fading out (Unreal's
/// `ExpireDuration`, as the editor's own notifications set it).
pub const EXPIRE: f64 = 3.0;
/// Seconds a failure stays: longer, to be read.
pub const EXPIRE_FAIL: f64 = 6.0;
/// At most this many at once; the oldest that isn't pending goes first.
pub const MAX_SHOWN: usize = 5;

/// A toast's state (Unreal's `SNotificationItem::ECompletionState`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToastKind {
    /// Information (Unreal's `CS_None`).
    Info,
    /// Work going on: a spinner; stays until [`Toasts::finish`].
    Pending,
    Success,
    Fail,
}

impl ToastKind {
    /// How long it stays before fading out; `None`: until it's finished.
    pub fn expire(self) -> Option<f64> {
        match self {
            Self::Pending => None,
            Self::Fail => Some(EXPIRE_FAIL),
            Self::Info | Self::Success => Some(EXPIRE),
        }
    }
}

/// Which toast, to finish it later.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ToastId(u64);

#[derive(Clone, Debug)]
pub struct Toast {
    pub id: ToastId,
    pub text: String,
    /// Smaller text under it; may be empty.
    pub sub_text: String,
    pub kind: ToastKind,
    /// When it came (seconds of the editor's clock).
    shown: f64,
    /// When it starts fading out; `None` while pending.
    fade_from: Option<f64>,
}

impl Toast {
    /// How visible it is at `now`: 0 to 1, fading in, then out.
    pub fn opacity(&self, now: f64) -> f32 {
        let fade_in = ((now - self.shown) / FADE_IN).clamp(0.0, 1.0);
        let fade_out = self.fade_from.map_or(1.0, |from| 1.0 - ((now - from) / FADE_OUT).clamp(0.0, 1.0));
        (fade_in * fade_out) as f32
    }

    fn gone(&self, now: f64) -> bool {
        self.fade_from.is_some_and(|from| now >= from + FADE_OUT)
    }
}

/// The toasts on screen, oldest first.
#[derive(Default, Debug)]
pub struct Toasts {
    list: Vec<Toast>,
    next: u64,
    /// The clock at the last [`Toasts::tick`].
    now: f64,
}

impl Toasts {
    /// Shows a toast. The same text as the newest one, still on screen and not
    /// pending, shows that one again for its full time rather than adding another
    /// (pressing Ctrl+Z on nothing ten times gives one "Nothing to undo").
    pub fn push(&mut self, kind: ToastKind, text: impl Into<String>, sub_text: impl Into<String>) -> ToastId {
        let (text, sub_text) = (text.into(), sub_text.into());
        let now = self.now;
        if let Some(last) = self.list.last_mut().filter(|t| t.kind != ToastKind::Pending) {
            if last.kind == kind && last.text == text && last.sub_text == sub_text {
                last.fade_from = kind.expire().map(|e| now + e);
                last.shown = last.shown.min(now - FADE_IN * f64::from(last.opacity(now)));
                return last.id;
            }
        }
        let id = ToastId(self.next);
        self.next += 1;
        self.list.push(Toast { id, text, sub_text, kind, shown: now, fade_from: kind.expire().map(|e| now + e) });
        while self.list.len() > MAX_SHOWN {
            let oldest = self.list.iter().position(|t| t.kind != ToastKind::Pending).unwrap_or(0);
            self.list.remove(oldest);
        }
        id
    }

    pub fn info(&mut self, text: impl Into<String>) -> ToastId {
        self.push(ToastKind::Info, text, "")
    }

    pub fn success(&mut self, text: impl Into<String>) -> ToastId {
        self.push(ToastKind::Success, text, "")
    }

    pub fn fail(&mut self, text: impl Into<String>) -> ToastId {
        self.push(ToastKind::Fail, text, "")
    }

    /// Work that has started: a spinner until [`Toasts::finish`].
    pub fn pending(&mut self, text: impl Into<String>) -> ToastId {
        self.push(ToastKind::Pending, text, "")
    }

    /// What an action gave: its message as information, or its error as a failure.
    pub fn result(&mut self, result: Result<String, String>) -> ToastId {
        match result {
            Ok(message) => self.info(message),
            Err(error) => self.fail(error),
        }
    }

    /// The work of a pending toast ended: it turns into `kind` (success or
    /// fail) with a new text, then fades out (Unreal's `SetCompletionState`,
    /// `SetText`, `ExpireAndFadeout`). If it's gone, a new one is shown.
    pub fn finish(&mut self, id: ToastId, kind: ToastKind, text: impl Into<String>, sub_text: impl Into<String>) {
        let now = self.now;
        match self.list.iter_mut().find(|t| t.id == id) {
            Some(toast) => {
                toast.kind = kind;
                toast.text = text.into();
                toast.sub_text = sub_text.into();
                toast.fade_from = kind.expire().map(|e| now + e);
            }
            None => {
                self.push(kind, text, sub_text);
            }
        }
    }

    /// A new sub-text for a toast still on screen (Unreal's `SetSubText`): a
    /// pending one's progress.
    pub fn set_sub_text(&mut self, id: ToastId, sub_text: impl Into<String>) {
        if let Some(toast) = self.list.iter_mut().find(|t| t.id == id) {
            toast.sub_text = sub_text.into();
        }
    }

    /// Moves the clock on and drops the toasts that have faded out.
    pub fn tick(&mut self, now: f64) {
        self.now = now;
        self.list.retain(|t| !t.gone(now));
    }

    pub fn now(&self) -> f64 {
        self.now
    }

    /// Oldest first.
    pub fn list(&self) -> &[Toast] {
        &self.list
    }

    #[cfg(test)]
    pub fn get(&self, id: ToastId) -> Option<&Toast> {
        self.list.iter().find(|t| t.id == id)
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }
}

// ---------------------------------------------------------------------------
// The game's C++, loaded as the editor starts
// ---------------------------------------------------------------------------

/// What to say about a C++ game library the engine tried to load: why it
/// couldn't (a failure), or a note though it works (information); nothing when
/// all is well. Unreal says so in a window as it starts.
pub fn game_code_toast(loaded: &Result<CppGameLibrary, CppGameError>) -> Option<(ToastKind, String, String)> {
    let file_name = |file: &std::path::Path| file.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
    match loaded {
        Err(error) => Some((
            ToastKind::Fail,
            "Couldn't load the game's C++".to_string(),
            format!("{}: {}", file_name(&error.file), error.message),
        )),
        Ok(game) => game.note.as_ref().map(|note| (ToastKind::Info, format!("Loaded {}", file_name(&game.file)), note.clone())),
    }
}

/// Shows [`game_code_toast`] for each library the engine tried to load, once.
pub fn report_game_code(mut state: ResMut<EditorState>, libraries: Option<Res<CppGameLibraries>>, mut told: Local<usize>) {
    let Some(libraries) = libraries else { return };
    for loaded in libraries.0.iter().skip(*told) {
        if let Some((kind, text, sub_text)) = game_code_toast(loaded) {
            state.toasts.push(kind, text, sub_text);
        }
    }
    *told = libraries.0.len();
}

/// The editor watches the game's C++ libraries and reloads one when it's built
/// again (Hot Reload; the game's exe doesn't).
pub fn watch_game_code(hot: Option<ResMut<CppHotReload>>) {
    if let Some(mut hot) = hot {
        hot.watch = true;
    }
}

/// What to say about a Hot Reload (Unreal's Live Coding notification, in our
/// words): reloaded, with what its classes lost; waiting for Play to stop; or
/// failed, the C++ loaded before kept.
pub fn hot_reload_toast(report: &CppHotReloadReport) -> (ToastKind, String, String) {
    let file = report.file.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
    match &report.outcome {
        CppReloadOutcome::Reloaded { classes, data_kinds, note, fields_gone, classes_gone, data_kinds_gone, left_out } => {
            let data = if data_kinds.is_empty() { String::new() } else { format!(", {} kinds of data", data_kinds.len()) };
            let mut said = vec![format!("{file}: {} classes{data}", classes.len())];
            if !fields_gone.is_empty() {
                said.push(format!("Fields gone: {}", fields_gone.join(", ")));
            }
            if !classes_gone.is_empty() {
                said.push(format!("Classes gone: {}", classes_gone.join(", ")));
            }
            if !data_kinds_gone.is_empty() {
                said.push(format!("Kinds of data gone (their files stay): {}", data_kinds_gone.join(", ")));
            }
            if !left_out.is_empty() {
                said.push(format!("Left out, their constructor threw an exception: {}", left_out.join(", ")));
            }
            said.extend(note.clone());
            // A class left out is a mistake in the code: a failure to be read.
            let kind = if left_out.is_empty() { ToastKind::Success } else { ToastKind::Fail };
            (kind, "Reloaded the game's C++".to_string(), said.join("\n"))
        }
        CppReloadOutcome::WaitsForFile => (
            ToastKind::Info,
            "Hot Reload waits for the file".to_string(),
            format!("{file} is still being written: reloaded once it's whole"),
        ),
        CppReloadOutcome::WaitsForPlayToStop => {
            let why = if report.by_hand { "asked" } else { "built again" };
            (ToastKind::Info, "Hot Reload waits for Play to stop".to_string(), format!("{file} ({why}): reloaded when you stop"))
        }
        CppReloadOutcome::Failed(error) => (
            ToastKind::Fail,
            "Hot Reload failed: the game's C++ is as it was".to_string(),
            format!("{file}: {}", error.message),
        ),
    }
}

/// Shows [`hot_reload_toast`] for each Hot Reload.
pub fn report_hot_reload(mut state: ResMut<EditorState>, mut reports: EventReader<CppHotReloadReport>) {
    for report in reports.read() {
        let (kind, text, sub_text) = hot_reload_toast(report);
        state.toasts.push(kind, text, sub_text);
    }
}

// ---------------------------------------------------------------------------
// Work that ends later: the level's saving, building lighting, baking a clip
// ---------------------------------------------------------------------------

/// A bake in the background that has run this long shows a toast with how far
/// it is; a quicker one (a small level) shows none.
pub const SHOW_BAKE_AFTER: std::time::Duration = std::time::Duration::from_millis(300);

/// What the "Baking lighting" toast says under it, for a bake running for
/// `running_for` and `progress` done (0 to 1): its percent, once it has run
/// [`SHOW_BAKE_AFTER`].
pub fn bake_progress_text(running_for: Option<std::time::Duration>, progress: Option<f32>) -> Option<String> {
    let progress = progress.filter(|_| running_for.is_some_and(|t| t >= SHOW_BAKE_AFTER))?;
    Some(format!("{:.0}%", (progress * 100.0).clamp(0.0, 100.0).floor()))
}

/// Turns what the engine reports into toasts: a level saved (or a save or load
/// that failed), lighting being baked and baked, a clip baked to the Sequencer.
pub fn report_work(
    mut state: ResMut<EditorState>,
    current: Res<CurrentLevel>,
    (report, build): (Res<BakeReport>, Option<Res<LightingBuild>>),
    (clip_job, active, entities): (Option<Res<SkeletonBakeJob>>, Res<ActiveSequence>, &bevy::ecs::entity::Entities),
    (mut seen, mut bakes_failed): (Local<(u32, u32)>, Local<u32>),
) {
    // Saves and loads: the engine's message, as the status bar showed it.
    // `seen` starts at a new `CurrentLevel`'s counts, so a level that failed to
    // open at startup (handled before this first runs) says so too.
    let counts = (current.saves, current.generation);
    let before = std::mem::replace(&mut *seen, counts);
    if let (true, Some(message)) = (current.is_changed(), &current.message) {
        if counts.0 != before.0 {
            // "Saved Apartment", and the file under it.
            let name = if current.name.is_empty() { "Untitled" } else { &current.name };
            let file = current.path.as_ref().and_then(|p| p.file_name()).map(|f| f.to_string_lossy().into_owned());
            state.toasts.push(ToastKind::Success, format!("Saved {name}"), file.unwrap_or_default());
        } else if counts.1 == before.1 {
            // Neither saved nor a new level: it failed.
            state.toasts.fail(message.clone());
        }
        // A level opened, made or recovered shows itself (recovering says so too).
    }
    // A bake that takes a while (after an edit, or Build > Bake Lighting) says
    // how far it is, as Unreal's lighting build does; the editor goes on meanwhile.
    let shown = build.as_deref().and_then(|build| bake_progress_text(build.running_for(), build.progress()));
    if let Some(done) = shown {
        let state = &mut *state;
        let id = *state.lighting_build.get_or_insert_with(|| state.toasts.pending("Baking lighting"));
        state.toasts.set_sub_text(id, done);
    }
    // A bake that failed: the light is as it was (the log says why).
    let failures = build.as_deref().map_or(0, |build| build.failures);
    if std::mem::replace(&mut *bakes_failed, failures) < failures {
        let (text, sub_text) = ("Couldn't bake the lighting", "The light is as it was: the Console says why");
        match state.lighting_build.take() {
            Some(id) => state.toasts.finish(id, ToastKind::Fail, text, sub_text),
            None => drop(state.toasts.push(ToastKind::Fail, text, sub_text)),
        }
    }
    if report.is_changed() && state.lighting_build.is_some() {
        let id = state.lighting_build.take().expect("checked");
        let sub = format!("{} meshes, {} vertices in {:.0} ms", report.meshes, report.vertices, report.millis);
        state.toasts.finish(id, ToastKind::Success, "Lighting baked", sub);
    }
    if clip_job.is_none() && state.clip_bake.is_some() {
        // The job also ends when its model goes away (deleted, undone, another
        // level opened): baked only if the Sequencer got the clip's keys for a
        // model that's still there.
        let (id, name, player) = state.clip_bake.take().expect("checked");
        let landed = active.sequence.name == format!("{name}_baked")
            && active.binding == Some(player)
            && entities.contains(player);
        if landed {
            state.toasts.finish(id, ToastKind::Success, format!("Baked {name}"), "Keys in the Timeline");
        } else {
            state.toasts.finish(id, ToastKind::Fail, format!("Couldn't bake {name}"), "Its model went away");
        }
    }
}

/// Turns a lightmap bake (Build > Bake Lighting, lit per pixel) into its toast:
/// how far it is while it takes a while, then baked, or failed.
pub fn report_lightmaps(
    mut state: ResMut<EditorState>,
    (report, build): (Option<Res<LightmapReport>>, Option<Res<LightmapBuild>>),
    mut failed: Local<u32>,
) {
    let shown = build.as_deref().and_then(|build| bake_progress_text(build.running_for(), build.progress()));
    if let Some(done) = shown {
        let state = &mut *state;
        let id = *state.lightmap_build.get_or_insert_with(|| state.toasts.pending("Baking lightmaps"));
        state.toasts.set_sub_text(id, done);
    }
    let failures = build.as_deref().map_or(0, |build| build.failures);
    if std::mem::replace(&mut *failed, failures) < failures {
        let (text, sub_text) = ("Couldn't bake the lightmaps", "They're as they were: the Console says why");
        match state.lightmap_build.take() {
            Some(id) => state.toasts.finish(id, ToastKind::Fail, text, sub_text),
            None => drop(state.toasts.push(ToastKind::Fail, text, sub_text)),
        }
    }
    let Some(report) = report.filter(|report| report.is_changed() && !report.is_added()) else { return };
    if let Some(id) = state.lightmap_build.take() {
        let sub = format!("{} objects, {} texels in {:.1} s", report.objects, report.texels, report.millis / 1000.0);
        state.toasts.finish(id, ToastKind::Success, "Lightmaps baked", sub);
    }
}

// ---------------------------------------------------------------------------
// Drawing
// ---------------------------------------------------------------------------

const WIDTH_MIN: f32 = 240.0;
const WIDTH_MAX: f32 = 420.0;
const PADDING: f32 = 12.0;
const ICON: f32 = 20.0;
const GAP: f32 = 8.0;
const MARGIN: f32 = 14.0;

/// Draws the toasts in the bottom right corner, above the status bar.
pub fn ui_toasts(mut contexts: EguiContexts, mut state: ResMut<EditorState>, time: Res<Time<Real>>) {
    let Some(ctx) = contexts.try_ctx_mut() else { return };
    // The clock moves every frame (so a new toast fades in from when it came);
    // that isn't a change to the editor's state.
    state.bypass_change_detection().toasts.tick(time.elapsed_secs_f64());
    let toasts = &state.toasts;
    if toasts.is_empty() {
        return;
    }
    let now = toasts.now();
    let layer = egui::LayerId::new(egui::Order::Tooltip, egui::Id::new("toasts"));
    let screen = ctx.screen_rect();
    let painter = ctx.layer_painter(layer);
    let mut bottom = screen.bottom() - STATUS_BAR_HEIGHT - MARGIN;
    for toast in toasts.list().iter().rev() {
        let opacity = toast.opacity(now);
        let mut painter = painter.clone();
        painter.set_opacity(opacity);
        let text_width = WIDTH_MAX - 2.0 * PADDING - ICON - PADDING;
        let text = painter.layout(toast.text.clone(), theme::bold(14.0), theme::TEXT, text_width);
        let sub = (!toast.sub_text.is_empty())
            .then(|| painter.layout(toast.sub_text.clone(), egui::FontId::proportional(12.0), theme::TEXT_DIM, text_width));
        let words_width = text.size().x.max(sub.as_ref().map_or(0.0, |s| s.size().x));
        let words_height = text.size().y + sub.as_ref().map_or(0.0, |s| 3.0 + s.size().y);
        let width = (2.0 * PADDING + ICON + PADDING + words_width).clamp(WIDTH_MIN, WIDTH_MAX);
        let height = 2.0 * PADDING + words_height.max(ICON);
        let rect = egui::Rect::from_min_size(
            egui::pos2(screen.right() - MARGIN - width, bottom - height),
            egui::vec2(width, height),
        );
        let shadow = egui::epaint::Shadow { offset: [0, 4], blur: 14, spread: 0, color: egui::Color32::from_black_alpha(140) };
        painter.add(shadow.as_shape(rect, 4));
        painter.rect(rect, 4, theme::BG_WIDGET, egui::Stroke::new(1.0_f32, theme::BG_HOVER), egui::StrokeKind::Inside);
        let icon = egui::Rect::from_center_size(
            egui::pos2(rect.left() + PADDING + ICON / 2.0, rect.center().y),
            egui::vec2(ICON, ICON),
        );
        draw_icon(&painter, icon, toast.kind, now);
        let words = egui::pos2(icon.right() + PADDING, rect.center().y - words_height / 2.0);
        let below = words.y + text.size().y + 3.0;
        painter.galley(words, text, theme::TEXT);
        if let Some(sub) = sub {
            painter.galley(egui::pos2(words.x, below), sub, theme::TEXT_DIM);
        }
        bottom = rect.top() - GAP;
    }
    // The spinner turns and the toasts fade while nothing else moves.
    ctx.request_repaint();
}

fn draw_icon(painter: &egui::Painter, rect: egui::Rect, kind: ToastKind, now: f64) {
    let glyph = |icon: &str, color| {
        painter.text(rect.center(), egui::Align2::CENTER_CENTER, icon, egui::FontId::proportional(ICON), color);
    };
    match kind {
        ToastKind::Info => glyph(icons::INFO, theme::TEXT_DIM),
        ToastKind::Success => glyph(icons::CHECK_CIRCLE, theme::PLAY),
        ToastKind::Fail => glyph(icons::X_CIRCLE, theme::STOP),
        ToastKind::Pending => {
            // Unreal's throbber, as a turning arc.
            let radius = rect.width() * 0.4;
            let start = (now * 5.0) as f32;
            let points: Vec<egui::Pos2> = (0..=24)
                .map(|i| {
                    let angle = start + i as f32 / 24.0 * std::f32::consts::TAU * 0.75;
                    rect.center() + radius * egui::vec2(angle.cos(), angle.sin())
                })
                .collect();
            painter.add(egui::Shape::line(points, egui::Stroke::new(2.5_f32, theme::ACCENT)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nos_engine::actor::cpp::CppGameFailure;

    #[test]
    fn a_hot_reload_says_what_it_did_in_our_words() {
        let report = |by_hand, outcome| CppHotReloadReport { file: "C:/game/Binaries/Game.dll".into(), by_hand, outcome };
        let reloaded = CppReloadOutcome::Reloaded {
            classes: vec!["Door".into(), "Lamp".into()],
            note: None,
            fields_gone: vec!["Door.creak".into()],
            classes_gone: vec!["Bell".into()],
            data_kinds: vec!["Item".into()],
            data_kinds_gone: vec!["Lock".into()],
            left_out: vec![],
        };
        let (kind, text, sub_text) = hot_reload_toast(&report(false, reloaded));
        assert_eq!((kind, text.as_str()), (ToastKind::Success, "Reloaded the game's C++"));
        assert_eq!(sub_text, "Game.dll: 2 classes, 1 kinds of data\nFields gone: Door.creak\nClasses gone: Bell\nKinds of data gone (their files stay): Lock");
        // A class whose constructor threw: said, as a failure, not as gone.
        let threw = CppReloadOutcome::Reloaded {
            classes: vec!["Door".into()],
            note: None,
            fields_gone: vec![],
            classes_gone: vec![],
            data_kinds: vec![],
            data_kinds_gone: vec![],
            left_out: vec!["Lamp".into()],
        };
        let (kind, _, sub_text) = hot_reload_toast(&report(false, threw));
        assert_eq!(kind, ToastKind::Fail);
        assert_eq!(sub_text, "Game.dll: 1 classes\nLeft out, their constructor threw an exception: Lamp");
        let (kind, text, sub_text) = hot_reload_toast(&report(true, CppReloadOutcome::WaitsForFile));
        assert_eq!((kind, text.as_str()), (ToastKind::Info, "Hot Reload waits for the file"));
        assert_eq!(sub_text, "Game.dll is still being written: reloaded once it's whole");
        let (kind, text, sub_text) = hot_reload_toast(&report(true, CppReloadOutcome::WaitsForPlayToStop));
        assert_eq!((kind, text.as_str(), sub_text.as_str()), (ToastKind::Info, "Hot Reload waits for Play to stop", "Game.dll (asked): reloaded when you stop"));
        let error = CppGameError {
            file: "C:/game/Binaries/Game.dll".into(),
            failure: CppGameFailure::OtherVersion,
            message: "it was built for engine API 1".into(),
        };
        let (kind, text, sub_text) = hot_reload_toast(&report(false, CppReloadOutcome::Failed(error)));
        assert_eq!(kind, ToastKind::Fail);
        assert_eq!((text.as_str(), sub_text.as_str()), ("Hot Reload failed: the game's C++ is as it was", "Game.dll: it was built for engine API 1"));
        for word in ["Live Coding", "Unreal"] {
            assert!(!text.contains(word) && !sub_text.contains(word), "our own words (rule 15)");
        }
    }

    #[test]
    fn a_game_library_that_didnt_load_is_a_failure_with_why() {
        let error = CppGameError { file: "C:/game/Binaries/Game.dll".into(), failure: CppGameFailure::Missing, message: "it isn't there".into() };
        let (kind, text, sub_text) = game_code_toast(&Err(error)).unwrap();
        assert_eq!((kind, text.as_str(), sub_text.as_str()), (ToastKind::Fail, "Couldn't load the game's C++", "Game.dll: it isn't there"));
    }

    #[test]
    fn toasts_queue_oldest_first_and_each_kind_keeps_its_own() {
        let mut toasts = Toasts::default();
        toasts.tick(1.0);
        let info = toasts.info("Undo: Move Sofa");
        let ok = toasts.success("Saved Apartment");
        let bad = toasts.fail("Save failed: disk full");
        let busy = toasts.pending("Baking lighting");
        let kinds: Vec<_> = toasts.list().iter().map(|t| (t.id, t.kind)).collect();
        assert_eq!(
            kinds,
            [(info, ToastKind::Info), (ok, ToastKind::Success), (bad, ToastKind::Fail), (busy, ToastKind::Pending)]
        );
        assert_eq!(toasts.result(Ok("Deleted a.png".into())), toasts.list()[4].id);
        assert_eq!(toasts.list()[4].kind, ToastKind::Info);
        toasts.result(Err("a.png isn't there any more".into()));
        assert_eq!(toasts.list().last().unwrap().kind, ToastKind::Fail);
        assert_eq!(toasts.list().len(), MAX_SHOWN, "the oldest went");
        assert!(toasts.get(info).is_none(), "the oldest went first");
        assert!(toasts.get(busy).is_some(), "never the one still working");
    }

    #[test]
    fn a_toast_fades_in_stays_fades_out_and_is_gone() {
        let mut toasts = Toasts::default();
        toasts.tick(10.0);
        let id = toasts.info("Copied C:/game/assets/a.png");
        let at = |toasts: &Toasts, t: f64| toasts.get(id).map(|toast| toast.opacity(t));
        assert_eq!(at(&toasts, 10.0), Some(0.0), "fading in");
        assert!((at(&toasts, 10.0 + FADE_IN / 2.0).unwrap() - 0.5).abs() < 1e-4);
        assert_eq!(at(&toasts, 10.0 + FADE_IN), Some(1.0));
        assert_eq!(at(&toasts, 10.0 + EXPIRE), Some(1.0), "stays until it expires");
        assert!((at(&toasts, 10.0 + EXPIRE + FADE_OUT / 2.0).unwrap() - 0.5).abs() < 1e-4, "fading out");
        toasts.tick(10.0 + EXPIRE + FADE_OUT - 0.01);
        assert!(toasts.get(id).is_some());
        toasts.tick(10.0 + EXPIRE + FADE_OUT);
        assert!(toasts.is_empty(), "faded out: gone");

        // A failure stays longer.
        let bad = toasts.fail("Load failed");
        toasts.tick(10.0 + EXPIRE + FADE_OUT + EXPIRE + FADE_OUT);
        assert!(toasts.get(bad).is_some());
    }

    #[test]
    fn the_same_message_again_shows_the_toast_again_rather_than_another() {
        let mut toasts = Toasts::default();
        toasts.tick(0.0);
        let first = toasts.info("Nothing to undo");
        toasts.tick(EXPIRE + FADE_OUT / 2.0); // half faded
        assert_eq!(toasts.info("Nothing to undo"), first);
        assert_eq!(toasts.list().len(), 1);
        let now = toasts.now();
        assert!(toasts.get(first).unwrap().opacity(now) > 0.49, "not dimmer than it was");
        assert_eq!(toasts.get(first).unwrap().opacity(now + FADE_IN), 1.0, "back to full");
        assert_eq!(toasts.get(first).unwrap().opacity(now + EXPIRE), 1.0, "for its full time again");
        assert_ne!(toasts.info("Nothing to redo"), first, "another text: another toast");
    }

    #[test]
    fn a_pending_toast_stays_until_it_turns_into_success_or_fail() {
        let mut toasts = Toasts::default();
        toasts.tick(0.0);
        let build = toasts.pending("Baking lighting");
        let bake = toasts.pending("Baking Walk");
        toasts.tick(1000.0);
        assert_eq!(toasts.get(build).unwrap().opacity(1000.0), 1.0, "a spinner as long as it works");

        toasts.finish(build, ToastKind::Success, "Lighting baked", "12 meshes, 3400 vertices in 15 ms");
        let done = toasts.get(build).unwrap();
        assert_eq!((done.kind, done.text.as_str()), (ToastKind::Success, "Lighting baked"));
        assert_eq!(done.sub_text, "12 meshes, 3400 vertices in 15 ms");
        assert_eq!(done.opacity(1000.0 + EXPIRE), 1.0);
        toasts.tick(1000.0 + EXPIRE + FADE_OUT);
        assert!(toasts.get(build).is_none(), "then fades out as any other");

        toasts.finish(bake, ToastKind::Fail, "Couldn't bake Walk", "");
        assert_eq!(toasts.get(bake).unwrap().kind, ToastKind::Fail);
        toasts.tick(1000.0 + EXPIRE + FADE_OUT + EXPIRE_FAIL + FADE_OUT);
        assert!(toasts.is_empty());

        // Finishing one that's gone still says how it ended.
        toasts.finish(bake, ToastKind::Success, "Baked Walk", "");
        assert_eq!(toasts.list()[0].text, "Baked Walk");
    }

    #[test]
    fn saving_building_lighting_and_baking_a_clip_report_as_toasts() {
        let mut world = World::new();
        world.init_resource::<EditorState>();
        world.init_resource::<CurrentLevel>();
        world.init_resource::<BakeReport>();
        world.init_resource::<ActiveSequence>();
        let mut system = IntoSystem::into_system(report_work);
        system.initialize(&mut world);
        let mut run = |world: &mut World| {
            system.run((), world);
        };
        run(&mut world);
        let toasts = |world: &World| -> Vec<(ToastKind, String, String)> {
            let state = world.resource::<EditorState>();
            state.toasts.list().iter().map(|t| (t.kind, t.text.clone(), t.sub_text.clone())).collect()
        };
        assert!(toasts(&world).is_empty(), "nothing at the start");

        // A save.
        let mut current = world.resource_mut::<CurrentLevel>();
        (current.name, current.saves, current.message) = ("Apartment".into(), 1, Some("Saved 12 objects".into()));
        current.path = Some("assets/levels/Apartment.level.ron".into());
        run(&mut world);
        assert_eq!(toasts(&world), [(ToastKind::Success, "Saved Apartment".into(), "Apartment.level.ron".into())]);

        // A save that failed: no new save, no new level.
        world.resource_mut::<CurrentLevel>().message = Some("Save failed: denied".into());
        run(&mut world);
        assert_eq!(toasts(&world)[1], (ToastKind::Fail, "Save failed: denied".into(), String::new()));

        // A level opened: nothing.
        let mut current = world.resource_mut::<CurrentLevel>();
        (current.generation, current.message) = (1, Some("Loaded 40 objects".into()));
        run(&mut world);
        assert_eq!(toasts(&world).len(), 2);

        // Baking lighting: pending until the bake reports.
        let id = world.resource_mut::<EditorState>().toasts.pending("Baking lighting");
        world.resource_mut::<EditorState>().lighting_build = Some(id);
        run(&mut world);
        assert_eq!(toasts(&world)[2].0, ToastKind::Pending, "no bake yet");
        *world.resource_mut::<BakeReport>() = BakeReport { meshes: 3, vertices: 120, millis: 4.2 };
        run(&mut world);
        assert_eq!(
            toasts(&world)[2],
            (ToastKind::Success, "Lighting baked".into(), "3 meshes, 120 vertices in 4 ms".into())
        );
        assert!(world.resource::<EditorState>().lighting_build.is_none());

        // A clip baked to the Sequencer: done when its job has gone, with the
        // clip's keys in the Sequencer for its model.
        let player = world.spawn_empty().id();
        let id = world.resource_mut::<EditorState>().toasts.pending("Baking Walk");
        world.resource_mut::<EditorState>().clip_bake = Some((id, "Walk".into(), player));
        let mut active = world.resource_mut::<ActiveSequence>();
        (active.sequence.name, active.binding) = ("Walk_baked".into(), Some(player));
        run(&mut world);
        assert_eq!(toasts(&world)[3], (ToastKind::Success, "Baked Walk".into(), "Keys in the Timeline".into()));

        // Its model went away during the bake: the job ends without keys, even
        // with an earlier bake of the same clip still in the Sequencer.
        let id = world.resource_mut::<EditorState>().toasts.pending("Baking Walk");
        world.resource_mut::<EditorState>().clip_bake = Some((id, "Walk".into(), player));
        world.despawn(player);
        run(&mut world);
        assert_eq!(toasts(&world)[4], (ToastKind::Fail, "Couldn't bake Walk".into(), "Its model went away".into()));
        let other = world.spawn_empty().id();
        let id = world.resource_mut::<EditorState>().toasts.pending("Baking Run");
        world.resource_mut::<EditorState>().clip_bake = Some((id, "Run".into(), other));
        run(&mut world);
        assert_eq!(toasts(&world).last().unwrap().1, "Couldn't bake Run", "the Sequencer has another clip's keys");
    }

    #[test]
    fn a_failed_bake_ends_its_toast() {
        let mut world = World::new();
        world.init_resource::<EditorState>();
        world.init_resource::<CurrentLevel>();
        world.init_resource::<BakeReport>();
        world.init_resource::<ActiveSequence>();
        world.init_resource::<LightingBuild>();
        let mut system = IntoSystem::into_system(report_work);
        system.initialize(&mut world);
        system.run((), &mut world);
        let id = world.resource_mut::<EditorState>().toasts.pending("Baking lighting");
        world.resource_mut::<EditorState>().lighting_build = Some(id);
        world.resource_mut::<LightingBuild>().failures = 1;
        system.run((), &mut world);
        let state = world.resource::<EditorState>();
        assert!(state.lighting_build.is_none());
        let toast = state.toasts.get(id).unwrap();
        assert_eq!((toast.kind, toast.text.as_str()), (ToastKind::Fail, "Couldn't bake the lighting"));
        // One that failed with no toast showing says so too.
        world.resource_mut::<EditorState>().toasts = Toasts::default();
        world.resource_mut::<LightingBuild>().failures = 2;
        system.run((), &mut world);
        let shown: Vec<_> = world.resource::<EditorState>().toasts.list().iter().map(|t| (t.kind, t.text.clone())).collect();
        assert_eq!(shown, [(ToastKind::Fail, "Couldn't bake the lighting".to_owned())]);
        system.run((), &mut world);
        assert_eq!(world.resource::<EditorState>().toasts.list().len(), 1, "once");
    }

    #[test]
    fn a_lightmap_bake_ends_its_toast() {
        let mut world = World::new();
        world.init_resource::<EditorState>();
        world.init_resource::<LightmapReport>();
        world.init_resource::<LightmapBuild>();
        let mut system = IntoSystem::into_system(report_lightmaps);
        system.initialize(&mut world);
        system.run((), &mut world);
        assert!(world.resource::<EditorState>().toasts.is_empty(), "nothing at the start");
        let id = world.resource_mut::<EditorState>().toasts.pending("Baking lightmaps");
        world.resource_mut::<EditorState>().lightmap_build = Some(id);
        system.run((), &mut world);
        assert_eq!(world.resource::<EditorState>().toasts.get(id).unwrap().kind, ToastKind::Pending);
        *world.resource_mut::<LightmapReport>() = LightmapReport { objects: 40, texels: 51200, pages: 1, millis: 2345.0 };
        system.run((), &mut world);
        let state = world.resource::<EditorState>();
        let toast = state.toasts.get(id).unwrap();
        assert_eq!((toast.kind, toast.text.as_str(), toast.sub_text.as_str()), (ToastKind::Success, "Lightmaps baked", "40 objects, 51200 texels in 2.3 s"));
        assert!(state.lightmap_build.is_none());
        world.resource_mut::<LightmapBuild>().failures = 1;
        system.run((), &mut world);
        let last = world.resource::<EditorState>().toasts.list().last().map(|t| (t.kind, t.text.clone()));
        assert_eq!(last, Some((ToastKind::Fail, "Couldn't bake the lightmaps".into())));
    }

    #[test]
    fn a_long_bake_says_how_far_it_is() {
        use std::time::Duration;
        assert_eq!(bake_progress_text(None, None), None, "no bake");
        assert_eq!(bake_progress_text(Some(Duration::from_millis(100)), Some(0.2)), None, "quick ones say nothing");
        assert_eq!(bake_progress_text(Some(SHOW_BAKE_AFTER), Some(0.426)).as_deref(), Some("42%"));
        assert_eq!(bake_progress_text(Some(Duration::from_secs(2)), Some(0.999)).as_deref(), Some("99%"), "100% only once baked");
    }

    #[test]
    fn a_level_that_fails_to_open_at_startup_says_so_and_one_that_opens_says_nothing() {
        // The startup load is handled before `report_work` first runs.
        for (generation, message, toast) in [
            (0, "Load failed: no such file", Some("Load failed: no such file")),
            (1, "Loaded 40 objects", None),
        ] {
            let mut world = World::new();
            world.init_resource::<EditorState>();
            world.init_resource::<BakeReport>();
            world.init_resource::<ActiveSequence>();
            world.insert_resource(CurrentLevel { generation, message: Some(message.into()), ..default() });
            let mut system = IntoSystem::into_system(report_work);
            system.initialize(&mut world);
            system.run((), &mut world);
            let state = world.resource::<EditorState>();
            let shown: Vec<_> = state.toasts.list().iter().map(|t| (t.kind, t.text.as_str())).collect();
            assert_eq!(shown, toast.map(|t| (ToastKind::Fail, t)).into_iter().collect::<Vec<_>>());
        }
    }
}
