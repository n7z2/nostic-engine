//! Curves opened in the editor: the **Curve** tab, the open ones in a strip at its top.
//! (Unreal: the Curve Editor a curve asset opens in.)
//!
//! - Its channels drawn on a graph, time along and value up, with rulers of both; each
//!   channel of a vector or colour curve in its own colour, shown or hidden by its box in
//!   **Channels**; a colour curve's colour over time in a strip over the graph. What a
//!   channel does before its first key and after its last is drawn on, dimmer.
//! - The wheel zooms (Ctrl: time only, Shift: value only), the right or middle button
//!   drags the view, **Frame All** (F) shows every key.
//! - A click chooses a key (Shift or Ctrl adds or takes one away), dragging over the graph
//!   chooses those in the box, dragging a key moves the keys chosen, a double click adds a
//!   key to the channel nearest there, Delete deletes those chosen. A chosen Smooth key's
//!   tangent handles can be dragged: an Auto key's become Manual, a Manual key's both
//!   sides move together (its arrive and leave kept equal), a Split key's one side alone.
//! - **Key** under the channels: the chosen key's time and value typed, its
//!   interpolation (Constant / Linear / Smooth) and tangents (Auto / Manual / Split) from
//!   dropdowns with radio buttons, a Manual key's tangent or a Split key's two; for several
//!   chosen, what they're all set to. **Before** and **After** of the channel chosen in
//!   Channels: Hold, Extend, Repeat, Repeat Offset, Ping Pong.
//! - As in the Data Table tab (`table_tab`, both a [`Document`]): an unsaved change marks
//!   it `*`, Save (Save Level's keys while it has the keys, File > Save Data File) writes
//!   it, Undo and Redo are its own then, closing it or the editor asks, a file changed
//!   outside is read again or asked about. Play reads it as it is here, saved or not, and
//!   while playing the game reads each change once it's let go of (`read_curve_again`).
//! - Drawn every frame it's shown, so kept cheap: its file's time is looked at once a
//!   second (read only when it changed), and a channel is a line of at most a point every
//!   [`PIXELS_PER_POINT`] pixels of the graph's width, and a few a key.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

use bevy::prelude::*;
use bevy_egui::egui;
use nos_engine::{
    actor::read_curve_again,
    curve::{Curve, CurveChannel, CurveExtrapolation, CurveInterpolation, CurveKey, CurveKind, CurveTangents, CURVE_EXTENSION},
    level::write_safely,
};

use crate::{
    content::{after_move, is_fixed, join, shown_name, ContentKind},
    data_assets::{self, DataNow},
    details::is_playing,
    document::{self, stamp_of, Answer, Document, OutsideChoice},
    layout::EditorTab,
    menu::MenuCommand,
    references::is_in,
    shortcuts::{self, Command as Key},
    theme::{self, icons},
    ui::EditorState,
};

/// How wide the column of channels and the chosen key's settings is.
const SIDE: f32 = 250.0;

/// How wide the value ruler is, and how tall the time ruler and a colour curve's strip.
const VALUE_RULER: f32 = 46.0;
const TIME_RULER: f32 = 20.0;
const STRIP: f32 = 18.0;

/// A key's size on the graph, how near the mouse must be to take it, and how long a
/// tangent handle is.
const KEY_SIZE: f32 = 4.5;
const NEAR: f32 = 7.0;
const HANDLE: f32 = 46.0;

/// At most a point of a channel's line every this many pixels of the graph's width (and a
/// few a key): what keeps drawing it cheap however it's zoomed.
pub(crate) const PIXELS_PER_POINT: f32 = 2.0;

/// The part of the graph shown: times from `t0` to `t1`, values from `v0` to `v1`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct View {
    pub t0: f32,
    pub t1: f32,
    pub v0: f32,
    pub v1: f32,
}

impl View {
    /// Pixels a unit of time, and a unit of value, on `plot`.
    fn scale(&self, plot: egui::Rect) -> (f32, f32) {
        (plot.width() / (self.t1 - self.t0), plot.height() / (self.v1 - self.v0))
    }

    /// Where `time` and `value` are on `plot`.
    pub fn to_screen(&self, plot: egui::Rect, time: f32, value: f32) -> egui::Pos2 {
        let (sx, sy) = self.scale(plot);
        egui::pos2(plot.left() + (time - self.t0) * sx, plot.bottom() - (value - self.v0) * sy)
    }

    /// The time and value at `at` on `plot`.
    pub fn from_screen(&self, plot: egui::Rect, at: egui::Pos2) -> (f32, f32) {
        let (sx, sy) = self.scale(plot);
        (self.t0 + (at.x - plot.left()) / sx, self.v0 + (plot.bottom() - at.y) / sy)
    }

    /// Every key of the channels `shown` of `curve` in sight, and their curve between:
    /// Frame All. One with no keys shows times and values from 0 to 1.
    pub fn framing(curve: &Curve, shown: &[bool]) -> Self {
        let channels: Vec<&CurveChannel> = curve.channels.iter().enumerate().filter(|(nth, _)| shown.get(*nth).copied().unwrap_or(true)).map(|(_, c)| c).collect();
        let times = channels.iter().filter_map(|channel| channel.time_range()).reduce(|(a, b), (c, d)| (a.min(c), b.max(d)));
        let Some((start, end)) = times else { return Self { t0: -0.1, t1: 1.1, v0: -0.1, v1: 1.1 } };
        let (mut low, mut high) = (f32::INFINITY, f32::NEG_INFINITY);
        for channel in &channels {
            // Its keys, and its curve between them, which can go past them.
            let samples = (0..=100).map(|nth| start + (end - start) * nth as f32 / 100.0).filter_map(|time| channel.value_at(time));
            for value in channel.keys.iter().map(|key| key.value).chain(samples).filter(|value| value.is_finite()) {
                (low, high) = (low.min(value), high.max(value));
            }
        }
        if !low.is_finite() {
            (low, high) = (0.0, 1.0);
        }
        let widen = |a: f32, b: f32, share: f32| {
            let (a, b) = if b - a < least_range(a, b) { (a - 0.5, b + 0.5) } else { (a, b) };
            let more = (b - a) * share;
            (a - more, b + more)
        };
        let ((t0, t1), (v0, v1)) = (widen(start, end, 0.06), widen(low, high, 0.1));
        Self { t0, t1, v0, v1 }
    }

    /// Zoomed in (a `factor` under 1) or out around `at` on `plot`, in time, in value or
    /// both.
    fn zoom(&mut self, plot: egui::Rect, at: egui::Pos2, time: f32, value: f32) {
        let (t, v) = self.from_screen(plot, at);
        let (t0, t1) = (t + (self.t0 - t) * time, t + (self.t1 - t) * time);
        let (v0, v1) = (v + (self.v0 - v) * value, v + (self.v1 - v) * value);
        if fits(t0, t1) {
            (self.t0, self.t1) = (t0, t1);
        }
        if fits(v0, v1) {
            (self.v0, self.v1) = (v0, v1);
        }
    }

    /// Moved by `delta` pixels on `plot`, as the graph is dragged.
    fn pan(&mut self, plot: egui::Rect, delta: egui::Vec2) {
        let (sx, sy) = self.scale(plot);
        let (dt, dv) = (-delta.x / sx, delta.y / sy);
        // Far out the numbers grow coarser, and the same width would shrink: no further.
        if fits(self.t0 + dt, self.t1 + dt) {
            (self.t0, self.t1) = (self.t0 + dt, self.t1 + dt);
        }
        if fits(self.v0 + dv, self.v1 + dv) {
            (self.v0, self.v1) = (self.v0 + dv, self.v1 + dv);
        }
    }
}

/// The least width a view from `a` to `b` can have, in time or in value: a ten-thousandth,
/// and more far from 0, where the numbers an `f32` holds are further apart.
fn least_range(a: f32, b: f32) -> f32 {
    (a.abs().max(b.abs()) * 1e-5).max(1e-4)
}

/// Whether a view can go from `a` to `b`: never so near that the numbers run out, nor so
/// far.
fn fits(a: f32, b: f32) -> bool {
    let range = b - a;
    range.is_finite() && range >= least_range(a, b) && range < 1e7
}

/// A key of the curve: its channel, and where it is in that channel's keys.
pub(crate) type KeyRef = (usize, usize);

/// What the mouse is doing on the graph.
#[derive(Clone, Debug, PartialEq)]
enum Drag {
    /// Moving the keys chosen: where it began, and where each was.
    Keys { from: egui::Pos2, start: Vec<(KeyRef, f32, f32)> },
    /// Turning the tangent of a key, as it leaves the key or arrives at it.
    Tangent { key: KeyRef, leave: bool },
    /// Choosing the keys in a box from where it began; `add`: to those chosen.
    Box { from: egui::Pos2, add: bool },
}

/// A curve open in the tab: the file ([`Document`], which it derefs to), what's chosen in
/// it and how it's shown.
pub(crate) struct OpenCurve {
    doc: Document<Curve>,
    /// The keys chosen.
    pub chosen: BTreeSet<KeyRef>,
    /// Each channel shown on the graph (its box in Channels), and the one whose Before and
    /// After are shown.
    pub shown: Vec<bool>,
    pub channel: usize,
    /// What's shown of the graph; none: every key, as it's drawn next (Frame All).
    pub view: Option<View>,
    drag: Option<Drag>,
    /// Where the graph was last drawn (for the tests and screenshots).
    pub plot: egui::Rect,
}

impl std::ops::Deref for OpenCurve {
    type Target = Document<Curve>;
    fn deref(&self) -> &Self::Target {
        &self.doc
    }
}

impl std::ops::DerefMut for OpenCurve {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.doc
    }
}

/// The names of the kinds of curves, as New > Curve offers them.
pub(crate) fn kind_name(kind: CurveKind) -> &'static str {
    match kind {
        CurveKind::Number => "Number",
        CurveKind::Vector => "Vector",
        CurveKind::Colour => "Colour",
    }
}

/// The colour a channel is drawn in: a number curve's the accent, a vector's or colour's
/// red, green and blue for X, Y, Z or R, G, B, and grey for A.
pub(crate) fn channel_colour(kind: CurveKind, nth: usize) -> egui::Color32 {
    match (kind, nth) {
        (CurveKind::Number, _) => theme::ACCENT,
        (_, 0) => theme::curve::RED,
        (_, 1) => theme::curve::GREEN,
        (_, 2) => theme::curve::BLUE,
        _ => theme::curve::ALPHA,
    }
}

/// The keys of `channel` by time, as indices into its keys; those at no time left out.
fn by_time(channel: &CurveChannel) -> Vec<usize> {
    let mut order: Vec<usize> = (0..channel.keys.len()).filter(|nth| channel.keys[*nth].time.is_finite()).collect();
    order.sort_by(|a, b| channel.keys[*a].time.total_cmp(&channel.keys[*b].time));
    order
}

/// The channel `nth` of `curve`, made (with no keys, as the ones before it) if the file
/// gave fewer.
fn channel_mut(curve: &mut Curve, nth: usize) -> &mut CurveChannel {
    while curve.channels.len() <= nth {
        curve.channels.push(CurveChannel::default());
    }
    &mut curve.channels[nth]
}

impl OpenCurve {
    pub(crate) fn open(root: &Path, path: &str) -> Result<Self, String> {
        let doc = Document::<Curve>::open(root, path)?;
        let parts = doc.now.kind.channel_names().len();
        Ok(Self { doc, chosen: BTreeSet::new(), shown: vec![true; parts], channel: 0, view: None, drag: None, plot: egui::Rect::NOTHING })
    }

    /// Its name, as Assets shows it.
    fn name(&self) -> String {
        shown_name(&self.path, Some(ContentKind::Curve))
    }

    /// The keys chosen are keys it has.
    fn keep_chosen(&mut self) {
        let curve = &self.doc.now;
        self.chosen.retain(|(channel, key)| curve.channels.get(*channel).is_some_and(|c| *key < c.keys.len()));
        self.drag = None;
    }

    fn undo_or_redo(&mut self, redo: bool) {
        if self.doc.undo_or_redo(redo) {
            self.keep_chosen();
        }
    }

    fn go_back_to_saved(&mut self) {
        self.doc.go_back_to_saved();
        self.keep_chosen();
    }

    fn use_files(&mut self, file: Curve) {
        self.doc.use_files(file);
        self.keep_chosen();
    }

    fn look(&mut self, root: &Path, time: f64) -> bool {
        let took = self.drag.is_none() && self.doc.look(root, time);
        if took {
            self.keep_chosen();
        }
        took
    }

    pub(crate) fn look_now(&mut self, root: &Path) -> bool {
        let took = self.doc.look_now(root);
        if took {
            self.keep_chosen();
        }
        took
    }

    fn save(&mut self, root: &Path) -> Result<(), String> {
        self.settle();
        self.look_now(root);
        self.doc.save(root, "Curve")
    }

    /// `change` done to the curve, the change called `label`: part of the change being
    /// made (a drag, typing), an undo step once it's let go of.
    pub(crate) fn change(&mut self, label: &str, change: impl FnOnce(&mut Curve)) {
        let before = self.doc.now.clone();
        change(&mut self.doc.now);
        self.doc.hold(before, label);
    }

    /// The change being made is over: its keys put in order of time (those chosen still
    /// chosen), and it's an undo step.
    pub(crate) fn settle(&mut self) {
        if self.doc.held.is_some() {
            self.sort_keys();
        }
        self.drag = None;
        self.doc.finish();
    }

    /// Each channel's keys in order of time, as Unreal keeps them; the keys chosen stay
    /// chosen where they go.
    fn sort_keys(&mut self) {
        for (channel, keys) in self.doc.now.channels.iter_mut().enumerate() {
            let mut order: Vec<usize> = (0..keys.keys.len()).collect();
            order.sort_by(|a, b| keys.keys[*a].time.total_cmp(&keys.keys[*b].time));
            if order.iter().enumerate().all(|(at, was)| at == *was) {
                continue;
            }
            let mut place = vec![0; order.len()];
            for (at, was) in order.iter().enumerate() {
                place[*was] = at;
            }
            keys.keys = order.iter().map(|was| keys.keys[*was]).collect();
            self.chosen = self.chosen.iter().map(|&(c, key)| if c == channel { (c, place[key]) } else { (c, key) }).collect();
        }
    }

    /// A key at `time` and `value` in the channel `channel`, Smooth with Auto tangents as
    /// Unreal's new keys are, and it alone chosen. A step of its own.
    pub(crate) fn add_key(&mut self, channel: usize, time: f32, value: f32) {
        self.settle();
        let key = CurveKey { time, value, ..Default::default() };
        let mut at = 0;
        self.change("Add Key", |curve| {
            let keys = &mut channel_mut(curve, channel).keys;
            keys.push(key);
            at = keys.len() - 1;
        });
        self.chosen = BTreeSet::from([(channel, at)]);
        self.channel = channel;
        self.settle();
    }

    /// The keys chosen deleted, as a step.
    pub(crate) fn delete_chosen(&mut self) {
        self.settle();
        if self.chosen.is_empty() {
            return;
        }
        let chosen = std::mem::take(&mut self.chosen);
        let label = if chosen.len() == 1 { "Delete Key" } else { "Delete Keys" };
        self.change(label, |curve| {
            for &(channel, key) in chosen.iter().rev() {
                if let Some(keys) = curve.channels.get_mut(channel).map(|c| &mut c.keys).filter(|keys| key < keys.len()) {
                    keys.remove(key);
                }
            }
        });
        self.settle();
    }

    /// The key `key`, if there is one.
    pub(crate) fn key(&self, (channel, key): KeyRef) -> Option<&CurveKey> {
        self.doc.now.channels.get(channel)?.keys.get(key)
    }

    /// Each key chosen given `set`, the change called `label`.
    fn set_chosen(&mut self, label: &str, set: impl Fn(&mut CurveKey, &CurveChannel)) {
        let chosen: Vec<KeyRef> = self.chosen.iter().copied().collect();
        self.change(label, |curve| {
            for (channel, key) in chosen {
                let Some(whole) = curve.channels.get(channel).cloned() else { continue };
                if let Some(one) = curve.channels[channel].keys.get_mut(key) {
                    set(one, &whole);
                }
            }
        });
    }

    /// The keys chosen go from the next on as `interpolation` says.
    pub(crate) fn set_interpolation(&mut self, interpolation: CurveInterpolation) {
        self.set_chosen("Set Interpolation", |key, _| key.interpolation = interpolation);
        self.settle();
    }

    /// The keys chosen get their tangents worked out (Auto) or as set (Manual, Split): one
    /// that was Auto keeps the tangents it had, now as set, and one made Manual takes its
    /// leave tangent for both sides, which Manual keeps equal.
    pub(crate) fn set_tangents(&mut self, tangents: CurveTangents) {
        let chosen: Vec<KeyRef> = self.chosen.iter().copied().collect();
        self.change("Set Tangents", |curve| {
            for (channel, key) in chosen {
                let Some(whole) = curve.channels.get(channel) else { continue };
                if key >= whole.keys.len() || whole.keys[key].tangents == tangents {
                    continue;
                }
                let (arrive, leave) = whole.tangents(key);
                let one = &mut curve.channels[channel].keys[key];
                (one.arrive, one.leave) = match (one.tangents, tangents) {
                    (_, CurveTangents::Auto) => (0.0, 0.0),
                    (CurveTangents::Auto, CurveTangents::Split) => (arrive, leave),
                    (_, CurveTangents::Manual) => (leave, leave),
                    (_, CurveTangents::Split) => (one.arrive, one.leave),
                };
                one.tangents = tangents;
            }
        });
        self.settle();
    }

    /// The tangent of `key` as it leaves it (`leave`) or arrives, `slope` value per unit of
    /// time, as its handle is dragged: an Auto key becomes Manual, a Manual one's both sides
    /// take it, a Split one's only that side.
    pub(crate) fn set_tangent(&mut self, (channel, key): KeyRef, leave: bool, slope: f32) {
        if !slope.is_finite() {
            return;
        }
        self.change("Turn Tangent", |curve| {
            let Some(one) = curve.channels.get_mut(channel).and_then(|c| c.keys.get_mut(key)) else { return };
            match one.tangents {
                CurveTangents::Split if leave => one.leave = slope,
                CurveTangents::Split => one.arrive = slope,
                CurveTangents::Auto | CurveTangents::Manual => (one.tangents, one.arrive, one.leave) = (CurveTangents::Manual, slope, slope),
            }
        });
    }

    /// What the channel `channel` does before its first key (`before`) or after its last.
    pub(crate) fn set_outside(&mut self, channel: usize, before: bool, outside: CurveExtrapolation) {
        self.settle();
        let label = if before { "Set Before" } else { "Set After" };
        self.change(label, |curve| {
            let one = channel_mut(curve, channel);
            *if before { &mut one.before } else { &mut one.after } = outside;
        });
        self.settle();
    }
}

/// The curves open in the editor.
#[derive(Default)]
pub struct OpenCurves {
    pub(crate) open: Vec<OpenCurve>,
    /// The one shown, of `open`.
    shown: usize,
    /// The tab was clicked last: Save, Undo, Redo, Delete and F are its own.
    focused: bool,
    /// Closing this one asks about its changes.
    pub(crate) closing: Option<String>,
}

impl OpenCurves {
    fn shown(&self) -> Option<&OpenCurve> {
        self.open.get(self.shown)
    }

    fn find(&mut self, path: &str) -> Option<&mut OpenCurve> {
        self.open.iter_mut().find(|one| one.path == path)
    }

    /// Whether the keys are the shown one's.
    pub fn has_keys(&self) -> bool {
        self.focused && self.shown().is_some()
    }

    /// Keys of the curve are chosen, while the tab has the keys: Delete is for them.
    pub fn keys_with_keys(&self) -> bool {
        self.has_keys() && self.shown().is_some_and(|one| !one.chosen.is_empty())
    }

    /// Something else was clicked.
    pub fn lose_keys(&mut self) {
        self.focused = false;
    }

    /// The tab isn't drawn: its question goes, and what's being changed is done.
    pub fn not_drawn(&mut self) {
        (self.focused, self.closing) = (false, None);
        self.open.iter_mut().for_each(OpenCurve::settle);
    }

    /// Play starts: the game reads them as they are now.
    pub fn hand_over(&mut self) {
        for one in &mut self.open {
            one.settle();
            one.doc.played = one.doc.now.clone();
        }
    }

    /// What the menus and the status bar need to know of them (`OpenDataAssets::now`).
    pub fn now(&self) -> DataNow {
        let shown = self.shown();
        DataNow {
            keys: self.has_keys(),
            shown: shown.map(OpenCurve::name),
            can_save: shown.is_some_and(|one| one.can_save()),
            undo: shown.and_then(|one| Some(one.undo.last()?.label.clone())),
            redo: shown.and_then(|one| Some(one.redo.last()?.label.clone())),
            unsaved: self.open.iter().filter(|one| one.unsaved()).map(OpenCurve::name).collect(),
        }
    }

    pub fn has_unsaved(&self) -> bool {
        self.open.iter().any(|one| one.unsaved())
    }

    /// Those with unsaved changes: their paths and their texts as they are now.
    pub fn unsaved_texts(&self) -> BTreeMap<String, String> {
        let unsaved = self.open.iter().filter(|one| one.unsaved());
        unsaved.filter_map(|one| Some((one.path.clone(), one.now.to_text().ok()?))).collect()
    }

    /// The paths of those with unsaved changes.
    pub fn unsaved_paths(&self) -> Vec<String> {
        self.open.iter().filter(|one| one.unsaved()).map(|one| one.path.clone()).collect()
    }

    /// They show what's saved again, for an editor that closes without saving.
    pub fn forget_changes(&mut self) {
        self.open.iter_mut().for_each(OpenCurve::go_back_to_saved);
    }

    /// Saves all with unsaved changes. Gives the names of those saved, and why not for the
    /// others.
    pub fn save_all(&mut self, root: &Path) -> (Vec<String>, Vec<String>) {
        let (mut saved, mut failed) = (Vec::new(), Vec::new());
        for one in self.open.iter_mut().filter(|one| one.unsaved()) {
            match one.save(root) {
                Ok(()) => saved.push(one.name()),
                Err(why) => failed.push(why),
            }
        }
        (saved, failed)
    }

    fn close(&mut self, path: &str) {
        let Some(at) = self.open.iter().position(|one| one.path == path) else { return };
        self.open.remove(at);
        if self.shown > at || self.shown == self.open.len() {
            self.shown = self.shown.saturating_sub(1);
        }
    }
}

fn curves(world: &mut World) -> &mut OpenCurves {
    &mut world.resource_mut::<EditorState>().into_inner().data.curves
}

/// Where the files are: where the game reads them from.
fn root(world: &World) -> std::path::PathBuf {
    data_assets::root(world.get_resource())
}

/// Makes a curve of `kind` with no keys yet in `folder`, as Unreal's new curve asset is
/// empty. Gives its path.
pub(crate) fn new_asset(root: &Path, folder: &str, kind: CurveKind) -> Result<String, String> {
    if is_fixed(folder) {
        return Err("Levels and C++ classes have folders of their own".into());
    }
    let first = join(folder, &format!("New Curve.{CURVE_EXTENSION}"));
    let taken = |path: &str| root.join(path).exists();
    let path = if taken(&first) { crate::content::copy_name(&first, taken) } else { first };
    let text = Curve::new(kind).to_text()?;
    write_safely(&root.join(&path), &text).map_err(|why| format!("Can't create {path}: {why}"))?;
    Ok(path)
}

/// Opens the curve at `path` in `assets/` in the tab, or shows it if it's open; says why
/// if it can't be read.
pub fn open(world: &mut World, path: &str) {
    let root = root(world);
    let state = &mut *world.resource_mut::<EditorState>();
    if state.data.curves.find(path).is_none() {
        match OpenCurve::open(&root, path) {
            Ok(one) => state.data.curves.open.push(one),
            Err(why) => {
                state.toasts.push(crate::toast::ToastKind::Fail, format!("Couldn't open {path}"), why);
                return;
            }
        }
    }
    state.data.curves.shown = state.data.curves.open.iter().position(|one| one.path == path).unwrap_or(0);
    // Shown, it has the keys.
    state.level_has_keys();
    state.content.lose_keys();
    state.data.curves.focused = true;
    state.open_tab = Some(EditorTab::Curve);
}

/// Save Data File while the tab has the keys: the one shown.
pub fn save_shown(world: &mut World) {
    let Some(path) = curves(world).shown().filter(|one| one.can_save()).map(|one| one.path.clone()) else { return };
    save(world, &path);
}

/// Saves the one at `path`; gives whether it could.
fn save(world: &mut World, path: &str) -> bool {
    let root = root(world);
    let state = &mut *world.resource_mut::<EditorState>();
    let Some(one) = state.data.curves.find(path) else { return false };
    let was_gone = one.gone;
    let result = one.save(&root).map(|()| format!("Saved {}", one.name()));
    if was_gone {
        state.content.look_again();
    }
    let saved = result.is_ok();
    state.toasts.result(result);
    saved
}

/// Save All's part here: those with unsaved changes.
pub fn save_all(world: &mut World) {
    for path in curves(world).unsaved_paths() {
        save(world, &path);
    }
}

/// While playing: what changed here, once it's let go of, is read by the game at once.
pub fn show_to_game(world: &mut World) {
    let changed: Vec<(String, String)> = {
        let Some(state) = world.get_resource::<EditorState>() else { return };
        let changed = state.data.curves.open.iter().filter(|one| one.held.is_none() && one.played != one.now);
        changed.filter_map(|one| Some((one.path.clone(), one.now.to_text().ok()?))).collect()
    };
    for (path, text) in changed {
        tell_game(world, &path, &text);
    }
}

/// Has the game that's playing read `text` for the curve at `path`.
fn tell_game(world: &mut World, path: &str, text: &str) {
    read_curve_again(world, path, text);
    if let (Some(one), Ok(curve)) = (curves(world).find(path), Curve::from_text(text)) {
        one.doc.played = curve;
    }
}

/// Undo or Redo of the one shown, while the tab has the keys.
pub fn undo_or_redo(world: &mut World, redo: bool) {
    let open = curves(world);
    let shown = open.shown;
    if let Some(one) = open.open.get_mut(shown).filter(|_| open.focused) {
        one.undo_or_redo(redo);
    }
}

/// Delete, while keys are chosen and the tab has the keys: they're deleted.
pub fn delete_chosen(world: &mut World) {
    let open = curves(world);
    let shown = open.shown;
    if let Some(one) = open.open.get_mut(shown).filter(|_| open.focused) {
        one.delete_chosen();
    }
}

/// After a file or folder of `assets/` was moved or renamed here: the open ones follow
/// it. (A curve names no other file.)
pub fn follow_move(world: &mut World, from: &str, to: &str) {
    let root = root(world);
    for one in &mut curves(world).open {
        if let Some(path) = after_move(&one.path, from, to) {
            one.doc.path = path;
            one.doc.stamp = stamp_of(&root, &one.doc.path);
        }
    }
}

/// Closes those that were deleted: `path`, or in the folder `path`.
pub fn close_deleted(world: &mut World, path: &str) {
    let open = curves(world);
    for gone in open.open.iter().map(|one| one.path.clone()).filter(|one| is_in(one, path)).collect::<Vec<_>>() {
        open.close(&gone);
    }
}

/// For screenshots: the keys chosen (`--curve-choose "0:2,0:3"`, a channel and a key's
/// place in it, in order of time), the chosen key moved to a time and value as typed in
/// Key (`--curve-key "0.3,0.5"`), what's shown of the graph (`--curve-view
/// "-1,2,-0.2,1.2"`: times from, to, values from, to).
pub fn set_up(world: &mut World, choose: Option<&str>, key: Option<&str>, view: Option<&str>) {
    let open = curves(world);
    let shown = open.shown;
    let Some(one) = open.open.get_mut(shown) else { return };
    let numbers = |text: &str, split: char| text.split(split).map(|n| n.trim().parse::<f32>().ok()).collect::<Option<Vec<f32>>>();
    if let Some(choose) = choose {
        one.chosen.clear();
        for pick in choose.split(',') {
            let Some([channel, nth]) = numbers(pick, ':').and_then(|n| <[f32; 2]>::try_from(n).ok()) else { continue };
            let channel = channel as usize;
            if let Some(key) = one.now.channels.get(channel).and_then(|c| by_time(c).get(nth as usize).copied()) {
                one.chosen.insert((channel, key));
                one.channel = channel;
            }
        }
    }
    if let (Some([time, value]), Some(&key)) = (key.and_then(|k| numbers(k, ',')).and_then(|n| <[f32; 2]>::try_from(n).ok()), one.chosen.first()) {
        one.change("Move Key", |curve| {
            if let Some(one) = curve.channels.get_mut(key.0).and_then(|c| c.keys.get_mut(key.1)) {
                (one.time, one.value) = (time, value);
            }
        });
        one.settle();
    }
    if let Some([t0, t1, v0, v1]) = view.and_then(|v| numbers(v, ',')).and_then(|n| <[f32; 4]>::try_from(n).ok()).filter(|[t0, t1, v0, v1]| t1 > t0 && v1 > v0) {
        one.view = Some(View { t0, t1, v0, v1 });
    }
}

// ---------------------------------------------------------------------------
// The tab
// ---------------------------------------------------------------------------

/// What the tab's own buttons do, after it's drawn.
enum Act {
    Show(usize),
    Save,
    Reveal,
    GoBack,
    /// Asks first if it has unsaved changes.
    Close(String),
    UseFiles,
    KeepMine,
}

/// The Curve tab.
pub fn curve_tab(ui: &mut egui::Ui, world: &mut World) {
    let root = root(world);
    tab_in(ui, world, &root);
}

pub(crate) fn tab_in(ui: &mut egui::Ui, world: &mut World, root: &Path) {
    let mut open = std::mem::take(curves(world));
    data_assets::take_focus(ui, &mut open.focused);
    let (mut act, mut said) = (None, None);
    let playing = is_playing(world);
    if open.open.is_empty() {
        ui.add_space(24.0);
        ui.vertical_centered(|ui| ui.weak("No curve is open.\nDouble-click one in Assets, or make one with New > Curve there."));
    } else {
        open.shown = open.shown.min(open.open.len() - 1);
        act = strip(ui, &open);
        let focused = open.focused;
        let one = &mut open.open[open.shown];
        if one.look(root, ui.input(|i| i.time)) {
            said = Some(format!("{} was changed outside the editor, and is shown as it is now", one.path));
        }
        // F: every key in sight, as Unreal's Frame All.
        if focused && !ui.ctx().wants_keyboard_input() && shortcuts::keymap(ui.ctx()).consume(Key::FocusSelected, ui.ctx()) {
            one.view = None;
        }
        act = bar(ui, one, playing).or(act);
        match document::outside_notice(ui, one.outside.as_ref(), one.gone) {
            Some(OutsideChoice::UseFiles) => act = Some(Act::UseFiles),
            Some(OutsideChoice::KeepMine) => act = Some(Act::KeepMine),
            None => {}
        }
        body(ui, one);
        // Once it's let go of.
        let busy = crate::import_settings::is_dragging_in(ui) || crate::import_settings::is_typing_in(ui) || ui.input(|i| i.pointer.any_down());
        if !busy {
            one.settle();
        }
    }
    *curves(world) = open;
    if let Some(text) = said {
        world.resource_mut::<EditorState>().toasts.info(text);
    }
    if let Some(act) = act {
        run(world, act);
    }
    ask_to_save(ui.ctx(), world);
}

/// The open ones, the shown one lit; unsaved ones have a `*`.
fn strip(ui: &mut egui::Ui, open: &OpenCurves) -> Option<Act> {
    let mut act = None;
    ui.horizontal_wrapped(|ui| {
        for (at, one) in open.open.iter().enumerate() {
            let star = if one.unsaved() { "*" } else { "" };
            let name = format!("{}  {}{star}", ContentKind::Curve.icon(), one.name());
            let chip = theme::toggle(ui, at == open.shown, name, &format!("{} curve · {}", kind_name(one.now.kind), one.path));
            if chip.clicked() {
                act = Some(Act::Show(at));
            }
            if chip.middle_clicked() {
                act = Some(Act::Close(one.path.clone()));
            }
        }
    });
    act
}

/// The shown one's buttons, and what it is.
fn bar(ui: &mut egui::Ui, one: &mut OpenCurve, playing: bool) -> Option<Act> {
    let mut act = None;
    let button = |ui: &mut egui::Ui, enabled: bool, icon: &str, hint: &str, why_not: &str| {
        ui.add_enabled_ui(enabled, |ui| theme::icon_button(ui, icon, hint).on_disabled_hover_text(format!("{hint}\n{why_not}"))).inner.clicked()
    };
    let keys = shortcuts::with_keys(ui.ctx(), "Save", Key::Menu(MenuCommand::SaveLevel));
    let frame = shortcuts::with_keys(ui.ctx(), "Frame All: every key in sight", Key::FocusSelected);
    let nothing = "Nothing unsaved";
    theme::panel_bar(ui, |ui| {
        if button(ui, true, icons::X, "Close", "") {
            act = Some(Act::Close(one.path.clone()));
        }
        if button(ui, !one.gone, icons::MAGNIFYING_GLASS, "Show in Assets", "Its file isn't there any more") {
            act = Some(Act::Reveal);
        }
        if button(ui, one.unsaved(), icons::CLOCK_COUNTER_CLOCKWISE, "Back to the saved file", nothing) {
            act = Some(Act::GoBack);
        }
        if button(ui, one.can_save(), icons::FLOPPY_DISK, &keys, nothing) {
            act = Some(Act::Save);
        }
        if button(ui, true, icons::CORNERS_OUT, &frame, "") {
            one.view = None;
        }
        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
            let count: usize = one.now.channels.iter().map(|channel| channel.keys.len()).sum();
            let about = match playing {
                true => "The game sees changes here as they're made; they stay after Stop.".to_owned(),
                false => format!("{} curve  ·  {count} key{}  ·  {}", kind_name(one.now.kind), if count == 1 { "" } else { "s" }, one.path),
            };
            ui.add(egui::Label::new(egui::RichText::new(about).size(11.5).color(theme::TEXT_DIM)).truncate());
        });
    });
    act
}

/// The channels and the chosen key's settings on the left, the graph beside them.
fn body(ui: &mut egui::Ui, one: &mut OpenCurve) {
    let side = egui::SidePanel::left(egui::Id::new(("curve side", one.path.as_str()))).resizable(true).default_width(SIDE).width_range(200.0..=420.0);
    side.frame(egui::Frame::NONE.inner_margin(egui::Margin { right: 8, ..egui::Margin::ZERO })).show_inside(ui, |ui| {
        egui::ScrollArea::vertical().id_salt(("curve settings", one.path.as_str())).show(ui, |ui| settings(ui, one));
    });
    egui::CentralPanel::default().frame(egui::Frame::NONE).show_inside(ui, |ui| graph(ui, one));
}

/// A dropdown with a radio button for each of `choices` (each with what it does); gives
/// the one clicked.
fn dropdown<T: Copy + PartialEq>(ui: &mut egui::Ui, id: &str, shown: &str, value: Option<T>, choices: &[(T, &str, &str)]) -> Option<T> {
    let mut clicked = None;
    egui::ComboBox::from_id_salt(id).selected_text(shown).width(130.0).show_ui(ui, |ui| {
        for (each, name, hint) in choices {
            if ui.radio(value == Some(*each), *name).on_hover_text(*hint).clicked() {
                clicked = Some(*each);
            }
        }
    });
    clicked
}

const INTERPOLATIONS: [(CurveInterpolation, &str, &str); 3] = [
    (CurveInterpolation::Constant, "Constant", "Its value until the next key, then at once the next's"),
    (CurveInterpolation::Linear, "Linear", "In a straight line to the next key"),
    (CurveInterpolation::Smooth, "Smooth", "A smooth bend to the next key, by the two keys' tangents"),
];

const TANGENTS: [(CurveTangents, &str, &str); 3] = [
    (CurveTangents::Auto, "Auto", "Worked out from the keys beside it: smooth through it, flat at a peak, never overshooting"),
    (CurveTangents::Manual, "Manual", "As set, one line through the key: both sides turn together"),
    (CurveTangents::Split, "Split", "As set, each side its own: a sharp corner at the key"),
];

const OUTSIDE: [(CurveExtrapolation, &str, &str); 5] = [
    (CurveExtrapolation::Hold, "Hold", "The end key's value, for ever"),
    (CurveExtrapolation::Extend, "Extend", "On in a straight line along the end key's outside tangent"),
    (CurveExtrapolation::Repeat, "Repeat", "Its keys again and again"),
    (CurveExtrapolation::RepeatOffset, "Repeat Offset", "Its keys again and again, each time from where the last ended"),
    (CurveExtrapolation::PingPong, "Ping Pong", "Its keys forwards, then backwards, then forwards again"),
];

fn name_of<T: PartialEq>(choices: &[(T, &'static str, &str)], value: T) -> &'static str {
    choices.iter().find(|(each, ..)| *each == value).map_or("", |(_, name, _)| *name)
}

/// A heading of the column on the left.
fn heading(ui: &mut egui::Ui, text: &str) {
    ui.add_space(4.0);
    ui.label(egui::RichText::new(text).font(theme::bold(11.0)).color(theme::TEXT_DIM));
}

/// Channels, with Before and After of the one chosen, and Key.
fn settings(ui: &mut egui::Ui, one: &mut OpenCurve) {
    let kind = one.now.kind;
    let names = kind.channel_names();
    heading(ui, "CHANNELS");
    for (nth, name) in names.iter().enumerate() {
        ui.horizontal(|ui| {
            let mut on = one.shown.get(nth).copied().unwrap_or(true);
            if ui.checkbox(&mut on, "").on_hover_text("Shown on the graph").changed() {
                if let Some(shown) = one.shown.get_mut(nth) {
                    *shown = on;
                }
                // What's hidden can't stay chosen.
                one.chosen.retain(|(channel, _)| *channel != nth || on);
            }
            let (dot, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
            ui.painter().circle_filled(dot.center(), 4.0, channel_colour(kind, nth));
            let count = one.now.channels.get(nth).map_or(0, |c| c.keys.len());
            let text = format!("{name}   {count} key{}", if count == 1 { "" } else { "s" });
            if ui.selectable_label(one.channel == nth, text).on_hover_text("Its Before and After are shown under").clicked() {
                one.channel = nth;
            }
        });
    }
    let nth = one.channel.min(names.len() - 1);
    let channel = one.now.channels.get(nth).cloned().unwrap_or_default();
    egui::Grid::new(("curve outside", one.path.as_str())).num_columns(2).spacing([8.0, 4.0]).show(ui, |ui| {
        for (before, label, hint) in [(true, "Before", "What it does before its first key"), (false, "After", "What it does after its last key")] {
            let now = if before { channel.before } else { channel.after };
            ui.label(label).on_hover_text(format!("{hint} ({})", names[nth]));
            if let Some(outside) = dropdown(ui, &format!("curve {label}"), name_of(&OUTSIDE, now), Some(now), &OUTSIDE) {
                one.set_outside(nth, before, outside);
            }
            ui.end_row();
        }
    });
    ui.add_space(6.0);
    ui.separator();
    key_settings(ui, one);
}

/// Key: the chosen key's time, value, interpolation and tangents; of several chosen, what
/// they're all set to.
fn key_settings(ui: &mut egui::Ui, one: &mut OpenCurve) {
    let chosen: Vec<KeyRef> = one.chosen.iter().copied().collect();
    let keys: Vec<CurveKey> = chosen.iter().filter_map(|key| one.key(*key).copied()).collect();
    heading(ui, &if keys.len() > 1 { format!("{} KEYS", keys.len()) } else { "KEY".to_owned() });
    if keys.is_empty() {
        ui.add(egui::Label::new(egui::RichText::new("Click a key on the graph to choose it, drag over the graph to choose several, double-click to add one.").color(theme::TEXT_DIM)).wrap());
        return;
    }
    let (names, first) = (one.now.kind.channel_names(), chosen[0]);
    // Steps as fine as a pixel of the graph.
    let view = one.view.unwrap_or(View { t0: 0.0, t1: 1.0, v0: 0.0, v1: 1.0 });
    let width = one.plot.width().max(100.0);
    let (time_step, value_step) = ((view.t1 - view.t0) / width, (view.v1 - view.v0) / one.plot.height().max(100.0));
    let all = |get: &dyn Fn(&CurveKey) -> String| {
        let first = get(&keys[0]);
        if keys.iter().all(|key| get(key) == first) { first } else { "Several".to_owned() }
    };
    egui::Grid::new(("curve key", one.path.as_str())).num_columns(2).spacing([8.0, 4.0]).show(ui, |ui| {
        if let [key] = keys[..] {
            ui.label("Channel");
            ui.label(egui::RichText::new(names.get(first.0).copied().unwrap_or("")).color(channel_colour(one.now.kind, first.0)));
            ui.end_row();
            let (mut time, mut value) = (key.time, key.value);
            ui.label("Time").on_hover_text("When it is, in whatever the game reads the curve by: seconds, hours, a share");
            let time_changed = ui.add(egui::DragValue::new(&mut time).speed(time_step).max_decimals(4)).changed();
            ui.end_row();
            ui.label("Value");
            let value_changed = ui.add(egui::DragValue::new(&mut value).speed(value_step).max_decimals(4)).changed();
            ui.end_row();
            if time_changed || value_changed {
                one.change(if time_changed { "Edit Key Time" } else { "Edit Key Value" }, |curve| {
                    if let Some(key) = curve.channels.get_mut(first.0).and_then(|c| c.keys.get_mut(first.1)) {
                        (key.time, key.value) = (time, value);
                    }
                });
            }
        }
        let interpolation = all(&|key| name_of(&INTERPOLATIONS, key.interpolation).to_owned());
        ui.label("Interpolation").on_hover_text("How it goes from the key to the next");
        let now = keys.iter().all(|key| key.interpolation == keys[0].interpolation).then_some(keys[0].interpolation);
        if let Some(chosen) = dropdown(ui, "curve interpolation", &interpolation, now, &INTERPOLATIONS) {
            one.set_interpolation(chosen);
        }
        ui.end_row();
        let tangents = all(&|key| name_of(&TANGENTS, key.tangents).to_owned());
        ui.label("Tangents").on_hover_text("How steeply a Smooth way leaves the key and arrives at it");
        let now = keys.iter().all(|key| key.tangents == keys[0].tangents).then_some(keys[0].tangents);
        if let Some(chosen) = dropdown(ui, "curve tangents", &tangents, now, &TANGENTS) {
            one.set_tangents(chosen);
        }
        ui.end_row();
        if let [key] = keys[..] {
            tangent_rows(ui, one, first, key);
        }
    });
    ui.add_space(6.0);
    let delete = shortcuts::with_keys(ui.ctx(), "Delete the chosen keys", Key::Menu(MenuCommand::Delete));
    if ui.button(format!("{}  Delete", icons::TRASH)).on_hover_text(delete).clicked() {
        one.delete_chosen();
    }
}

/// A chosen key's tangents: Auto's worked out (greyed), Manual's one, Split's two.
fn tangent_rows(ui: &mut egui::Ui, one: &mut OpenCurve, at: KeyRef, key: CurveKey) {
    let (arrive, leave) = one.now.channels.get(at.0).map_or((0.0, 0.0), |c| c.tangents(at.1));
    let slope = |ui: &mut egui::Ui, value: &mut f32, enabled: bool| ui.add_enabled(enabled, egui::DragValue::new(value).speed(0.01).max_decimals(3)).on_hover_text("Value per unit of time").changed();
    match key.tangents {
        CurveTangents::Auto | CurveTangents::Manual => {
            let manual = key.tangents == CurveTangents::Manual;
            let mut value = if manual { key.leave } else { leave };
            ui.label("Tangent").on_hover_text(if manual { "Both sides of the key, as one line through it" } else { "As Auto works it out; choose Manual or Split to set it" });
            if slope(ui, &mut value, manual) {
                one.set_tangent(at, true, value);
            }
            ui.end_row();
            if !manual && (arrive - leave).abs() > 1e-6 {
                ui.label("Arrive");
                let mut arrive = arrive;
                slope(ui, &mut arrive, false);
                ui.end_row();
            }
        }
        CurveTangents::Split => {
            let (mut arrive, mut leave) = (key.arrive, key.leave);
            ui.label("Arrive").on_hover_text("How steeply it arrives at the key");
            if slope(ui, &mut arrive, true) {
                one.set_tangent(at, false, arrive);
            }
            ui.end_row();
            ui.label("Leave").on_hover_text("How steeply it leaves the key");
            if slope(ui, &mut leave, true) {
                one.set_tangent(at, true, leave);
            }
            ui.end_row();
        }
    }
}

/// A step between lines of a ruler that makes them about `every` pixels apart: 1, 2 or 5
/// of a power of ten.
fn ruler_step(range: f32, pixels: f32, every: f32) -> f32 {
    let rough = range / (pixels / every).max(1.0);
    let power = 10f32.powf(rough.log10().floor());
    [1.0, 2.0, 5.0, 10.0].into_iter().map(|times| power * times).find(|step| *step >= rough).unwrap_or(power * 10.0)
}

/// The most lines a ruler draws, whatever its view and step.
const RULER_LINES: usize = 400;

/// Where a ruler's lines go from `from` to `to`, `step` apart: each a whole number of
/// steps, at most [`RULER_LINES`] of them, none when the step isn't a number above 0.
fn ruler_lines(from: f32, to: f32, step: f32) -> Vec<f32> {
    if !(step > 0.0 && step.is_finite() && from.is_finite() && to.is_finite()) {
        return Vec::new();
    }
    let (step, first, last) = (step as f64, (from as f64 / step as f64).ceil(), (to as f64 / step as f64).floor());
    if last < first {
        return Vec::new();
    }
    let count = ((last - first) as usize).saturating_add(1).min(RULER_LINES);
    (0..count).map(|nth| ((first + nth as f64) * step) as f32).collect()
}

/// A number of a ruler, with as many decimals as its `step` needs.
fn ruler_text(value: f32, step: f32) -> String {
    let decimals = (-step.log10().floor()).max(0.0) as usize;
    let text = format!("{value:.decimals$}");
    if text.trim_start_matches('-').chars().all(|c| c == '0' || c == '.') { format!("{:.decimals$}", 0.0) } else { text }
}

/// The line of `channel` as it's drawn on `plot` showing `view`: between its first key
/// and its last, and the parts before and after them (what Before and After say). At most
/// a point every [`PIXELS_PER_POINT`] pixels of width, and three a key.
pub(crate) fn channel_lines(channel: &CurveChannel, view: View, plot: egui::Rect) -> (Vec<egui::Pos2>, Vec<Vec<egui::Pos2>>) {
    let order = by_time(channel);
    let (Some(&first), Some(&last)) = (order.first(), order.last()) else { return (Vec::new(), Vec::new()) };
    let at = |time: f32, value: f32| view.to_screen(plot, time, value);
    let (sx, _) = view.scale(plot);
    // Sampled along from `start` to `end`, only where it's in sight.
    let sampled = |start: f32, end: f32, points: &mut Vec<egui::Pos2>| {
        let (from, to) = (start.max(view.t0), end.min(view.t1));
        if to <= from {
            return;
        }
        let count = (((to - from) * sx / PIXELS_PER_POINT).ceil() as usize).clamp(1, 8192);
        for nth in 0..=count {
            let time = from + (to - from) * nth as f32 / count as f32;
            if let Some(value) = channel.value_at(time) {
                points.push(at(time, value));
            }
        }
    };
    let mut inside = Vec::new();
    for pair in order.windows(2) {
        let (a, b) = (&channel.keys[pair[0]], &channel.keys[pair[1]]);
        if b.time < view.t0 || a.time > view.t1 {
            continue;
        }
        inside.push(at(a.time, a.value));
        match a.interpolation {
            CurveInterpolation::Constant => inside.push(at(b.time, a.value)),
            CurveInterpolation::Linear => {}
            CurveInterpolation::Smooth if b.time > a.time => sampled(a.time, b.time, &mut inside),
            CurveInterpolation::Smooth => {}
        }
        inside.push(at(b.time, b.value));
    }
    if order.len() == 1 && (view.t0..=view.t1).contains(&channel.keys[first].time) {
        inside.push(at(channel.keys[first].time, channel.keys[first].value));
    }
    let (start, end) = (channel.keys[first].time, channel.keys[last].time);
    let mut outside = Vec::new();
    for (from, to) in [(view.t0, start), (end, view.t1)] {
        let mut points = Vec::new();
        sampled(from, to, &mut points);
        if points.len() > 1 {
            outside.push(points);
        }
    }
    (inside, outside)
}

/// The keys of the channels shown, where they're drawn: each with its place on `plot`.
fn keys_drawn(one: &OpenCurve, view: View, plot: egui::Rect) -> Vec<(KeyRef, egui::Pos2)> {
    let shown = |nth: usize| one.shown.get(nth).copied().unwrap_or(true);
    let channels = one.now.channels.iter().enumerate().filter(|(nth, _)| shown(*nth));
    channels.flat_map(|(nth, channel)| channel.keys.iter().enumerate().filter(|(_, key)| key.time.is_finite() && key.value.is_finite()).map(move |(key, k)| ((nth, key), view.to_screen(plot, k.time, k.value)))).collect()
}

/// The tangent handles of the keys chosen that have them: a Smooth way leaving the key
/// (`leave`) or arriving at it. Each the key, which side, and where its end is.
fn handles(one: &OpenCurve, view: View, plot: egui::Rect) -> Vec<(KeyRef, bool, egui::Pos2, egui::Pos2)> {
    let (sx, sy) = view.scale(plot);
    let mut all = Vec::new();
    for &(nth, key) in &one.chosen {
        let Some(channel) = one.now.channels.get(nth).filter(|_| one.shown.get(nth).copied().unwrap_or(true)) else { continue };
        let order = by_time(channel);
        let Some(place) = order.iter().position(|k| *k == key) else { continue };
        let this = &channel.keys[key];
        let (arrive, leave) = channel.tangents(key);
        let centre = view.to_screen(plot, this.time, this.value);
        let end = |slope: f32, way: f32| {
            let towards = egui::vec2(sx, -slope * sy);
            centre + towards.normalized() * HANDLE * way
        };
        let before = place.checked_sub(1).map(|at| &channel.keys[order[at]]);
        if before.is_some_and(|key| key.interpolation == CurveInterpolation::Smooth) {
            all.push(((nth, key), false, centre, end(arrive, -1.0)));
        }
        if this.interpolation == CurveInterpolation::Smooth && place + 1 < order.len() {
            all.push(((nth, key), true, centre, end(leave, 1.0)));
        }
    }
    all
}

/// The key nearest `at`, if one is near enough to take.
fn key_at(one: &OpenCurve, view: View, plot: egui::Rect, at: egui::Pos2) -> Option<KeyRef> {
    let near = keys_drawn(one, view, plot).into_iter().map(|(key, place)| (key, place.distance(at))).filter(|(_, far)| *far <= NEAR);
    near.min_by(|a, b| a.1.total_cmp(&b.1)).map(|(key, _)| key)
}

/// The channel shown nearest `value` at `time`, for a key added there: one without keys
/// only if none has any (the one chosen in Channels first).
fn nearest_channel(one: &OpenCurve, time: f32, value: f32) -> Option<usize> {
    let shown: Vec<usize> = (0..one.now.kind.channel_names().len()).filter(|nth| one.shown.get(*nth).copied().unwrap_or(true)).collect();
    let far = |nth: &usize| one.now.channels.get(*nth).and_then(|c| c.value_at(time)).map_or(f32::INFINITY, |there| (there - value).abs());
    let nearest = shown.iter().copied().filter(|nth| far(nth).is_finite()).min_by(|a, b| far(a).total_cmp(&far(b)));
    nearest.or_else(|| shown.contains(&one.channel).then_some(one.channel)).or(shown.first().copied())
}

/// The graph: rulers, each channel shown, its keys, the chosen ones' tangent handles, and
/// what the mouse does on it.
fn graph(ui: &mut egui::Ui, one: &mut OpenCurve) {
    let whole = ui.available_rect_before_wrap();
    let strip = (one.now.kind == CurveKind::Colour).then(|| egui::Rect::from_min_size(whole.min + egui::vec2(VALUE_RULER, 0.0), egui::vec2(whole.width() - VALUE_RULER, STRIP)));
    let top = if strip.is_some() { STRIP + 4.0 } else { 0.0 };
    let area = egui::Rect::from_min_max(whole.min + egui::vec2(0.0, top), whole.max);
    let plot = egui::Rect::from_min_max(area.min + egui::vec2(VALUE_RULER, 0.0), area.max - egui::vec2(0.0, TIME_RULER));
    let response = ui.allocate_rect(area, egui::Sense::click_and_drag());
    if plot.width() < 20.0 || plot.height() < 20.0 {
        return;
    }
    one.plot = plot;
    let mut view = *one.view.get_or_insert_with(|| View::framing(&one.doc.now, &one.shown));
    interact(ui, one, &response, &mut view, plot);
    one.view = Some(view);
    let painter = ui.painter_at(area);
    painter.rect_filled(plot, 3.0, theme::BG_DARKEST);
    rulers(&painter, view, plot, area);
    if let Some(strip) = strip {
        gradient(ui, &one.now, view, strip);
    }
    let curve = &one.doc.now;
    let painter = ui.painter_at(plot);
    for (nth, channel) in curve.channels.iter().enumerate().take(curve.kind.channel_names().len()) {
        if !one.shown.get(nth).copied().unwrap_or(true) {
            continue;
        }
        let colour = channel_colour(curve.kind, nth);
        let (inside, outside) = channel_lines(channel, view, plot);
        for part in outside {
            painter.add(egui::Shape::dashed_line(&part, egui::Stroke::new(1.5_f32, colour.gamma_multiply(0.55)), 6.0, 4.0));
        }
        painter.add(egui::Shape::line(inside, egui::Stroke::new(2.0_f32, colour)));
    }
    for (key, _, centre, end) in handles(one, view, plot) {
        painter.line_segment([centre, end], egui::Stroke::new(1.5_f32, theme::curve::HANDLE));
        painter.circle(end, 3.5, theme::BG_WIDGET, egui::Stroke::new(1.5_f32, theme::ACCENT_LIGHT));
        let _ = key;
    }
    for (key, at) in keys_drawn(one, view, plot) {
        let chosen = one.chosen.contains(&key);
        let fill = if chosen { egui::Color32::WHITE } else { channel_colour(curve.kind, key.0) };
        let size = if chosen { KEY_SIZE + 1.0 } else { KEY_SIZE };
        let diamond = vec![at + egui::vec2(0.0, -size), at + egui::vec2(size, 0.0), at + egui::vec2(0.0, size), at + egui::vec2(-size, 0.0)];
        painter.add(egui::Shape::convex_polygon(diamond, fill, egui::Stroke::new(1.0_f32, if chosen { theme::ACCENT } else { theme::BG_DARKEST })));
    }
    if let (Some(Drag::Box { from, .. }), Some(now)) = (&one.drag, response.interact_pointer_pos()) {
        let rect = egui::Rect::from_two_pos(*from, now);
        painter.rect(rect, 0.0, theme::ACCENT.gamma_multiply(0.12), egui::Stroke::new(1.0_f32, theme::ACCENT), egui::StrokeKind::Inside);
    }
    if curve.channels.iter().all(|channel| channel.keys.is_empty()) {
        painter.text(plot.center(), egui::Align2::CENTER_CENTER, "No keys yet: double-click to add one", egui::FontId::proportional(13.0), theme::TEXT_DIM);
    }
}

/// The grid's lines and the rulers' numbers: time under the graph, value beside it.
fn rulers(painter: &egui::Painter, view: View, plot: egui::Rect, area: egui::Rect) {
    let font = egui::FontId::proportional(11.0);
    let faint = egui::Stroke::new(1.0_f32, theme::BG_WIDGET);
    let zero = egui::Stroke::new(1.0_f32, theme::BG_HOVER);
    let step = ruler_step(view.t1 - view.t0, plot.width(), 90.0);
    for time in ruler_lines(view.t0, view.t1, step) {
        let x = view.to_screen(plot, time, 0.0).x;
        painter.vline(x, plot.y_range(), if time.abs() < step * 1e-3 { zero } else { faint });
        painter.text(egui::pos2(x, plot.bottom() + 3.0), egui::Align2::CENTER_TOP, ruler_text(time, step), font.clone(), theme::TEXT_DIM);
    }
    let step = ruler_step(view.v1 - view.v0, plot.height(), 40.0);
    for value in ruler_lines(view.v0, view.v1, step) {
        let y = view.to_screen(plot, 0.0, value).y;
        painter.hline(plot.x_range(), y, if value.abs() < step * 1e-3 { zero } else { faint });
        // Not cut in half by the top of the graph.
        if y >= plot.top() + 7.0 {
            painter.text(egui::pos2(area.left() + VALUE_RULER - 6.0, y), egui::Align2::RIGHT_CENTER, ruler_text(value, step), font.clone(), theme::TEXT_DIM);
        }
    }
}

/// A colour curve's colour over the times shown, in a strip over the graph, a checker
/// under it showing through where it's see-through.
fn gradient(ui: &egui::Ui, curve: &Curve, view: View, strip: egui::Rect) {
    let painter = ui.painter_at(strip);
    let square = STRIP / 2.0;
    let mut x = strip.left();
    let mut nth = 0;
    while x < strip.right() {
        for row in 0..2 {
            let cell = egui::Rect::from_min_size(egui::pos2(x, strip.top() + row as f32 * square), egui::vec2(square, square));
            painter.rect_filled(cell, 0.0, theme::PICTURE_SQUARES[(nth + row) % 2]);
        }
        (x, nth) = (x + square, nth + 1);
    }
    let every = 3.0;
    let mut x = strip.left();
    while x < strip.right() {
        let time = view.t0 + (x + every / 2.0 - strip.left()) / strip.width() * (view.t1 - view.t0);
        let part = curve.values_at(time);
        let byte = |nth: usize| (part.get(nth).copied().unwrap_or(1.0).clamp(0.0, 1.0) * 255.0).round() as u8;
        let colour = egui::Color32::from_rgba_unmultiplied(byte(0), byte(1), byte(2), byte(3));
        painter.rect_filled(egui::Rect::from_min_max(egui::pos2(x, strip.top()), egui::pos2((x + every).min(strip.right()), strip.bottom())), 0.0, colour);
        x += every;
    }
    painter.rect_stroke(strip, 2.0, egui::Stroke::new(1.0_f32, theme::BG_WIDGET), egui::StrokeKind::Inside);
}

/// What the mouse does on the graph: zoom, drag the view, choose, move and add keys, turn
/// tangents.
fn interact(ui: &egui::Ui, one: &mut OpenCurve, response: &egui::Response, view: &mut View, plot: egui::Rect) {
    let (scroll, zoom, modifiers, pointer) = ui.input(|i| (i.smooth_scroll_delta, i.zoom_delta(), i.modifiers, i.pointer.clone()));
    let adding = modifiers.shift || modifiers.command;
    if let Some(at) = response.hover_pos() {
        // Ctrl with the wheel is egui's zoom: time only. Shift turns it sideways: value only.
        if zoom != 1.0 {
            view.zoom(plot, at, 1.0 / zoom, 1.0);
        } else if scroll.y != 0.0 {
            let factor = (-scroll.y * 0.004).exp();
            view.zoom(plot, at, factor, factor);
        } else if scroll.x != 0.0 {
            view.zoom(plot, at, 1.0, (-scroll.x * 0.004).exp());
        }
    }
    if response.dragged_by(egui::PointerButton::Secondary) || response.dragged_by(egui::PointerButton::Middle) {
        view.pan(plot, response.drag_delta());
    }
    if response.drag_started_by(egui::PointerButton::Primary) {
        let from = pointer.press_origin().unwrap_or_default();
        let handle = handles(one, *view, plot).into_iter().find(|(_, _, _, end)| end.distance(from) <= NEAR);
        one.drag = Some(match (handle, key_at(one, *view, plot, from)) {
            (Some((key, leave, ..)), _) => Drag::Tangent { key, leave },
            (None, Some(key)) => {
                if !one.chosen.contains(&key) {
                    if !adding {
                        one.chosen.clear();
                    }
                    one.chosen.insert(key);
                }
                let start = one.chosen.iter().filter_map(|&at| one.key(at).map(|k| (at, k.time, k.value))).collect();
                Drag::Keys { from, start }
            }
            (None, None) => Drag::Box { from, add: adding },
        });
    }
    let now = pointer.interact_pos();
    match (&one.drag, now) {
        (Some(Drag::Keys { from, start }), Some(now)) if response.dragged_by(egui::PointerButton::Primary) => {
            let (sx, sy) = view.scale(plot);
            let (dt, dv) = ((now.x - from.x) / sx, -(now.y - from.y) / sy);
            let start = start.clone();
            let label = if start.len() == 1 { "Move Key" } else { "Move Keys" };
            one.change(label, |curve| {
                for ((channel, key), time, value) in start {
                    if let Some(one) = curve.channels.get_mut(channel).and_then(|c| c.keys.get_mut(key)) {
                        (one.time, one.value) = (time + dt, value + dv);
                    }
                }
            });
        }
        (Some(Drag::Tangent { key, leave }), Some(now)) if response.dragged_by(egui::PointerButton::Primary) => {
            let (key, leave) = (*key, *leave);
            if let Some(k) = one.key(key) {
                let centre = view.to_screen(plot, k.time, k.value);
                let (sx, sy) = view.scale(plot);
                let delta = now - centre;
                // Never past straight up or down.
                let across = if leave { delta.x.max(1.0) } else { delta.x.min(-1.0) };
                one.set_tangent(key, leave, -(delta.y / sy) / (across / sx));
            }
        }
        _ => {}
    }
    if response.drag_stopped() {
        if let (Some(Drag::Box { from, add }), Some(now)) = (one.drag.clone(), now) {
            let rect = egui::Rect::from_two_pos(from, now);
            if !add {
                one.chosen.clear();
            }
            one.chosen.extend(keys_drawn(one, *view, plot).into_iter().filter(|(_, at)| rect.contains(*at)).map(|(key, _)| key));
        }
        one.settle();
    }
    if response.double_clicked() {
        if let Some(at) = now.filter(|at| plot.contains(*at) && key_at(one, *view, plot, *at).is_none()) {
            let (time, value) = view.from_screen(plot, at);
            if let Some(channel) = nearest_channel(one, time, value) {
                one.add_key(channel, time, value);
            }
        }
    } else if response.clicked() {
        match (now.and_then(|at| key_at(one, *view, plot, at)), adding) {
            (Some(key), true) => {
                if !one.chosen.remove(&key) {
                    one.chosen.insert(key);
                }
            }
            (Some(key), false) => {
                one.chosen = BTreeSet::from([key]);
                one.channel = key.0;
            }
            (None, true) => {}
            (None, false) => one.chosen.clear(),
        }
    }
}

fn run(world: &mut World, act: Act) {
    let state = &mut *world.resource_mut::<EditorState>();
    let open = &mut state.data.curves;
    let shown = open.shown;
    let Some(one) = open.open.get_mut(shown) else { return };
    match act {
        Act::Show(at) => {
            one.settle();
            open.shown = at;
        }
        Act::Save => save_shown(world),
        Act::Reveal => {
            let path = one.path.clone();
            state.content.reveal(&path);
        }
        Act::GoBack => one.go_back_to_saved(),
        Act::UseFiles => {
            if let Some(document::Outside::Changed(file)) = one.outside.take() {
                one.use_files(file);
            }
        }
        Act::KeepMine => one.keep_mine(),
        Act::Close(path) => {
            let Some(one) = open.find(&path) else { return };
            one.settle();
            if one.unsaved() {
                open.closing = Some(path);
            } else {
                open.close(&path);
            }
        }
    }
}

/// "Save the changes?", closing one with some.
fn ask_to_save(ctx: &egui::Context, world: &mut World) {
    let Some(path) = curves(world).closing.clone() else { return };
    let Some(answer) = document::ask_to_save(ctx, "unsaved curve", &shown_name(&path, Some(ContentKind::Curve))) else { return };
    // Why not, if it can't be saved, is a toast.
    let close_it = match answer {
        Answer::Save => save(world, &path),
        Answer::DontSave => true,
        Answer::Cancel => false,
    };
    // Closed without saving while playing: the game has what's saved again.
    let playing = is_playing(world);
    let saved = curves(world).find(&path).filter(|one| close_it && playing && one.played != one.saved).map(|one| one.saved.to_text());
    if let Some(Ok(text)) = saved {
        tell_game(world, &path, &text);
    }
    let open = curves(world);
    if close_it {
        open.close(&path);
    }
    open.closing = None;
}

#[cfg(test)]
#[path = "curve_tab_tests.rs"]
mod tests;
