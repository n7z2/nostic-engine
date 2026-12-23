//! Animation States files opened in the editor: the **Animation States** tab, with the
//! open ones in a strip at its top. (Unreal: the Animation Blueprint editor, its state
//! machine, a blend space's samples and its Anim Preview Editor.)
//!
//! - On the left a model playing them as they're edited (`nos_engine::widget::look` with a
//!   [`StatesLook`]): the file's Preview Model, turned, moved and zoomed with the mouse as
//!   in the Model tab, the state it's in written on it.
//! - On the right: **Preview** (the model, its values as sliders), **Values**, **States**
//!   (a list; the chosen one's clip or blend, speed, loop, Start Again On Entry) and
//!   **Transitions** (a list in the order they're tried; the chosen one's ends, tests, At
//!   Clip End and blend time). Lists and fields, not a graph (EDITOR.md, Later).
//! - A change counts at once, in the preview too, and is written to its file once it's
//!   let go of, as the Model tab's; Undo and Redo are its own while it has the keys. A
//!   name changed is changed where it's used. What the game would say doesn't fit is said
//!   at the top. A file changed outside is read again.
//! - Nothing is drawn for one that isn't shown.

use std::{path::Path, sync::Arc, time::SystemTime};

use bevy::{ecs::world::CommandQueue, prelude::*};
use bevy_egui::{egui, EguiUserTextures};
use nos_engine::{
    anim::states::{AnimCondition, AnimPlays, AnimState, AnimTest, AnimTransition, AnimValue, AnimValueKind, AnimationStates, BlendClip, StatesLook},
    level::write_safely,
    widget::{
        look::{LookedAt, ModelLook},
        ModelView,
    },
};

use crate::{
    asset_picker::Library,
    content::{after_move, shown_name, ContentKind},
    details::{self, Files, Panel},
    details_view::DetailsViewOptions,
    layout::EditorTab,
    property_menu,
    references::is_in,
    shortcuts::{self, Command as Key},
    theme::{self, icons},
    thumbs::Thumbnails,
    ui::{assets_root, EditorHidden, EditorState},
};

/// How many undo steps each keeps.
const STEPS: usize = 200;

/// How often the open ones' files are looked at, in seconds.
const LOOK_EVERY: f64 = 1.0;

/// This panel's name for what's kept between frames (`property_menu`, `details_view`).
const PANEL: &str = "animation states";

/// How wide the side with its settings is at first.
const SIDE: f32 = 380.0;

/// How far the mouse may move in a click, in points.
const CLICK: f32 = 5.0;

/// Shown for a transition from any state.
const ANY: &str = "Any State";

/// What it was, to go back (or on) to, and what that undoes.
#[derive(Clone)]
struct Step {
    label: String,
    states: AnimationStates,
}

/// What the mouse drags in the picture.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Drag {
    Press(f32),
    Orbit,
    Pan,
}

/// An Animation States file open in the tab.
struct OpenFile {
    /// Its path in `assets/`.
    path: String,
    now: AnimationStates,
    /// As its file was when it was last read or written.
    saved: AnimationStates,
    /// `now`, as the preview plays it.
    shared: Arc<AnimationStates>,
    /// Its file when it was last read or written, and when it was last looked at.
    stamp: Option<SystemTime>,
    looked: f64,
    /// Why its file can't be read now (what's shown is as it was).
    unreadable: Option<String>,
    undo: Vec<Step>,
    redo: Vec<Step>,
    /// As it was before the change being dragged or typed.
    held: Option<AnimationStates>,
    /// What draws its preview: a [`ModelView`] with a [`ModelLook`].
    look: Entity,
    picture: Option<(Handle<Image>, egui::TextureId)>,
    /// The clips of the Preview Model, when it's been read.
    clips: Vec<String>,
    framed: bool,
    drag: Option<Drag>,
    /// The preview's values, by name (Unreal's Anim Preview Editor): not the file's.
    values: Vec<(String, f32)>,
    playing: bool,
    start_over: u32,
    /// The state and transition chosen in their lists.
    state: Option<usize>,
    way: Option<usize>,
}

/// The Animation States files open in the editor.
#[derive(Default)]
pub struct OpenStates {
    open: Vec<OpenFile>,
    /// The one shown, of `open`.
    shown: usize,
    search: String,
    /// The tab was clicked last: Undo and Redo are its own.
    focused: bool,
}

impl OpenStates {
    fn shown(&self) -> Option<&OpenFile> {
        self.open.get(self.shown)
    }

    /// The file the keys are for, while the tab has them.
    pub fn with_keys(&self) -> Option<&str> {
        self.shown().filter(|_| self.focused).map(|one| one.path.as_str())
    }

    pub fn lose_keys(&mut self) {
        self.focused = false;
    }

    /// What Undo and Redo would take back or do again, while the tab has the keys.
    pub fn steps(&self) -> (Option<String>, Option<String>) {
        let Some(one) = self.shown().filter(|_| self.focused) else { return default() };
        (one.undo.last().map(|step| step.label.clone()), one.redo.last().map(|step| step.label.clone()))
    }
}

/// The tab isn't drawn: nothing is drawn for it. What was typed counts.
pub fn not_drawn(world: &mut World) {
    let_go(world, &assets_root());
    let open = &mut world.resource_mut::<EditorState>().into_inner().anim_states;
    open.focused = false;
    open.open.iter_mut().for_each(|one| one.drag = None);
    let looks: Vec<Entity> = open.open.iter().map(|one| one.look).collect();
    rest(world, &looks);
}

/// The editor closes, or opens another level: what's typed and isn't written yet is kept.
pub fn keep_typed(world: &mut World) {
    let_go(world, &assets_root());
}

/// Writes what was changed and isn't written yet.
fn let_go(world: &mut World, root: &Path) {
    let open = std::mem::take(&mut world.resource_mut::<EditorState>().anim_states.open);
    let mut failed = Vec::new();
    let open: Vec<OpenFile> = open
        .into_iter()
        .map(|mut one| {
            if let Err(why) = one.finish(root) {
                failed.push(why);
            }
            one
        })
        .collect();
    let state = &mut *world.resource_mut::<EditorState>();
    state.anim_states.open = open;
    for why in failed {
        state.toasts.fail(why);
    }
}

/// These aren't seen: nothing is drawn for them.
fn rest(world: &mut World, looks: &[Entity]) {
    for look in looks {
        if let Some(mut look) = world.get_mut::<ModelLook>(*look).filter(|look| look.size != UVec2::ZERO) {
            look.size = UVec2::ZERO;
        }
    }
}

/// Opens the Animation States file at `path` in `assets/` in the tab, or shows it if it's
/// open. One that can't be read isn't, and says why.
pub fn open(world: &mut World, path: &str) {
    open_in(world, &assets_root(), path);
}

fn open_in(world: &mut World, root: &Path, path: &str) {
    let_go(world, root);
    if !world.resource::<EditorState>().anim_states.open.iter().any(|one| one.path == path) {
        let read = std::fs::read_to_string(root.join(path)).map_err(|e| e.to_string()).and_then(|text| AnimationStates::from_text(&text));
        let states = match read {
            Ok(states) => states,
            Err(why) => {
                world.resource_mut::<EditorState>().toasts.fail(format!("{path} can't be read: {why}"));
                return;
            }
        };
        let view = ModelView { model: states.preview_model.clone(), ..default() };
        let look = ModelLook { background: theme::bevy_colour(theme::BG_THUMB), accent: theme::bevy_colour(theme::ACCENT), ..default() };
        let look = world.spawn((Name::new("Animation States Tab"), EditorHidden, view, look)).id();
        let values = states.values.iter().map(|value| (value.name.clone(), default_of(value))).collect();
        let one = OpenFile {
            path: path.to_owned(),
            shared: Arc::new(states.clone()),
            saved: states.clone(),
            now: states,
            stamp: stamp_of(root, path),
            looked: f64::NEG_INFINITY,
            unreadable: None,
            undo: Vec::new(),
            redo: Vec::new(),
            held: None,
            look,
            picture: None,
            clips: Vec::new(),
            framed: false,
            drag: None,
            values,
            playing: true,
            start_over: 0,
            state: None,
            way: None,
        };
        world.resource_mut::<EditorState>().anim_states.open.push(one);
    }
    let state = &mut *world.resource_mut::<EditorState>();
    state.anim_states.shown = state.anim_states.open.iter().position(|one| one.path == path).unwrap_or(0);
    // Shown, it has the keys.
    state.level_has_keys();
    state.content.lose_keys();
    state.anim_states.focused = true;
    state.open_tab = Some(EditorTab::AnimationStates);
}

fn close(world: &mut World, root: &Path, path: &str) {
    let_go(world, root);
    let open = &mut world.resource_mut::<EditorState>().into_inner().anim_states;
    let Some(at) = open.open.iter().position(|one| one.path == path) else { return };
    let one = open.open.remove(at);
    if open.shown > at || open.shown == open.open.len() {
        open.shown = open.shown.saturating_sub(1);
    }
    if let (Some((image, _)), Some(mut textures)) = (one.picture, world.get_resource_mut::<EguiUserTextures>()) {
        textures.remove_image(&image);
    }
    world.despawn(one.look);
}

/// After a file or folder was moved or renamed in Assets: their own paths, and their
/// Preview Models'.
pub fn follow_move(world: &mut World, from: &str, to: &str) {
    let root = assets_root();
    let mut looks = Vec::new();
    for one in &mut world.resource_mut::<EditorState>().anim_states.open {
        if let Some(path) = after_move(&one.path, from, to) {
            one.path = path;
            one.stamp = stamp_of(&root, &one.path);
        }
        if let Some(model) = after_move(&one.now.preview_model, from, to).filter(|_| !one.now.preview_model.is_empty()) {
            // Written to its file as the tab lets go of it, as a change made in it.
            let before = one.now.clone();
            one.now.preview_model.clone_from(&model);
            one.held.get_or_insert(before);
            looks.push((one.look, model));
        }
    }
    for (look, model) in looks {
        if let Some(mut view) = world.get_mut::<ModelView>(look) {
            view.model = model;
        }
    }
}

/// Closes those that were deleted: `path`, or in the folder `path`.
pub fn close_deleted(world: &mut World, path: &str) {
    let open = &world.resource::<EditorState>().anim_states;
    let gone: Vec<String> = open.open.iter().map(|one| one.path.clone()).filter(|one| is_in(one, path)).collect();
    let root = assets_root();
    for one in gone {
        // Nothing is written for it any more.
        if let Some(open) = world.resource_mut::<EditorState>().anim_states.open.iter_mut().find(|open| open.path == one) {
            open.held = None;
        }
        close(world, &root, &one);
    }
}

/// Undo or Redo of the one shown, while the tab has the keys.
pub fn undo_or_redo(world: &mut World, redo: bool) {
    undo_or_redo_in(world, &assets_root(), redo);
}

pub(crate) fn undo_or_redo_in(world: &mut World, root: &Path, redo: bool) {
    let state = &mut *world.resource_mut::<EditorState>();
    let open = &mut state.anim_states;
    if !open.focused {
        return;
    }
    let shown = open.shown;
    let Some(one) = open.open.get_mut(shown).filter(|one| one.held.is_none()) else { return };
    let (from, to) = if redo { (&mut one.redo, &mut one.undo) } else { (&mut one.undo, &mut one.redo) };
    let Some(step) = from.pop() else { return };
    to.push(Step { label: step.label, states: std::mem::replace(&mut one.now, step.states) });
    if let Err(why) = one.write(root) {
        state.toasts.fail(why);
    }
}

/// For screenshots: the preview's values (`--states-values "Speed=2,Hurt=1"`), and the
/// state or transition chosen in its list (`--states-choose "Moving"`, `"Idle > Moving"`).
pub fn set_up(world: &mut World, values: Option<&str>, choose: Option<&str>) {
    let open = &mut world.resource_mut::<EditorState>().into_inner().anim_states;
    let Some(one) = open.open.get_mut(open.shown) else { return };
    for (name, value) in values.into_iter().flat_map(|list| list.split(',')).filter_map(|one| one.split_once('=')) {
        let (name, value) = (name.trim(), value.trim().parse().unwrap_or(0.0));
        if let Some(at) = one.values.iter_mut().find(|(known, _)| known == name) {
            at.1 = value;
        }
    }
    let Some(name) = choose else { return };
    match name.split_once('>') {
        Some((from, to)) => {
            let (from, to) = (from.trim(), to.trim());
            let from = if from == ANY { "" } else { from };
            one.way = one.now.transitions.iter().position(|way| way.from == from && way.to == to);
        }
        None => one.state = one.now.states.iter().position(|state| state.name == name),
    }
}

/// When its file was last changed.
fn stamp_of(root: &Path, path: &str) -> Option<SystemTime> {
    std::fs::metadata(root.join(path)).and_then(|meta| meta.modified()).ok()
}

/// What a value is as it starts, as the preview keeps it.
fn default_of(value: &AnimValue) -> f32 {
    match value.default {
        AnimValueKind::Number(n) => n,
        AnimValueKind::Flag(on) => f32::from(u8::from(on)),
    }
}

impl OpenFile {
    /// Writes it to its file, and keeps that as what was written.
    fn write(&mut self, root: &Path) -> Result<(), String> {
        write_safely(&root.join(&self.path), &self.now.to_text()).map_err(|why| format!("Can't write {why}"))?;
        (self.saved, self.stamp, self.unreadable) = (self.now.clone(), stamp_of(root, &self.path), None);
        Ok(())
    }

    /// A change being dragged or typed is over: it's an undo step, written.
    fn finish(&mut self, root: &Path) -> Result<(), String> {
        let Some(before) = self.held.take() else { return Ok(()) };
        if before == self.now {
            return Ok(());
        }
        let label = what_changed(&before, &self.now).to_owned();
        self.undo.push(Step { label, states: before });
        if self.undo.len() > STEPS {
            self.undo.remove(0);
        }
        self.redo.clear();
        self.write(root)
    }

    /// Its file is looked at now and then: one changed outside is read again, an undo
    /// step. One that can't be read is said, and not written over until it's changed here.
    fn follow(&mut self, root: &Path, time: f64) {
        if time - self.looked < LOOK_EVERY || self.held.is_some() {
            return;
        }
        self.looked = time;
        let stamp = stamp_of(root, &self.path);
        if stamp == self.stamp || stamp.is_none() {
            return;
        }
        self.stamp = stamp;
        let read = std::fs::read_to_string(root.join(&self.path)).map_err(|e| e.to_string()).and_then(|text| AnimationStates::from_text(&text));
        match read {
            Ok(states) if states != self.now => {
                self.undo.push(Step { label: "Read Again".into(), states: std::mem::replace(&mut self.now, states.clone()) });
                self.redo.clear();
                (self.saved, self.unreadable) = (states, None);
            }
            Ok(_) => self.unreadable = None,
            Err(why) => self.unreadable = Some(why),
        }
    }

    /// Takes over its picture, its model's clips, and the state the preview is in.
    fn follow_look(&mut self, world: &mut World) {
        let Some(at) = world.get::<LookedAt>(self.look).cloned() else { return };
        self.clips = at.facts.as_ref().and_then(|facts| facts.file.as_ref()).map(|file| file.clips.iter().map(|clip| clip.name.clone()).collect()).unwrap_or_default();
        if self.picture.as_ref().map(|(image, _)| image) != at.picture.as_ref() {
            let Some(mut textures) = world.get_resource_mut::<EguiUserTextures>() else { return };
            if let Some((old, _)) = self.picture.take() {
                textures.remove_image(&old);
            }
            self.picture = at.picture.map(|image| (image.clone(), textures.add_image(image)));
        }
    }

    /// The preview's values are those of the file's, by name: one added starts as its
    /// default, one gone goes.
    fn match_values(&mut self) {
        let old = std::mem::take(&mut self.values);
        self.values = self.now.values.iter().map(|value| (value.name.clone(), old.iter().find(|(name, _)| *name == value.name).map_or(default_of(value), |(_, n)| *n))).collect();
    }
}

/// What Undo of a change from `before` to `after` says it takes back.
fn what_changed(before: &AnimationStates, after: &AnimationStates) -> &'static str {
    match () {
        _ if before.preview_model != after.preview_model => "Change Preview Model",
        _ if before.values != after.values => "Change Values",
        _ if before.start != after.start => "Change Start State",
        _ if before.states != after.states => "Change States",
        _ => "Change Transitions",
    }
}

// ---------------------------------------------------------------------------
// The tab
// ---------------------------------------------------------------------------

/// What the tab's own buttons do, after it's drawn.
enum Act {
    Show(usize),
    Close(String),
    Reveal,
}

/// The Animation States tab.
pub fn states_tab(ui: &mut egui::Ui, world: &mut World) {
    tab_in(ui, world, &assets_root());
}

fn tab_in(ui: &mut egui::Ui, world: &mut World, root: &Path) {
    property_menu::start_frame_of(ui.ctx(), PANEL, || world.get_resource_mut::<bevy_egui::EguiClipboard>()?.get_text());
    let mut open = std::mem::take(&mut world.resource_mut::<EditorState>().anim_states);
    crate::data_assets::take_focus(ui, &mut open.focused);
    let (mut act, mut queue, mut failed) = (None, CommandQueue::default(), None);
    if open.open.is_empty() {
        ui.add_space(24.0);
        ui.vertical_centered(|ui| ui.weak("No Animation States file is open.\nDouble-click one in Assets, or make one with + New there."));
    } else {
        act = strip(ui, &open);
        let shown = open.shown;
        let others: Vec<Entity> = open.open.iter().enumerate().filter(|(nth, _)| *nth != shown).map(|(_, one)| one.look).collect();
        rest(world, &others);
        let focused = open.focused;
        let one = &mut open.open[shown];
        one.follow(root, ui.input(|i| i.time));
        one.follow_look(world);
        let before = one.now.clone();
        act = bar(ui, one).or(act);
        notices(ui, one);
        let side = egui::SidePanel::right("states_side").default_width(SIDE).width_range(260.0..=640.0);
        side.frame(egui::Frame::NONE.inner_margin(egui::Margin { left: 8, ..egui::Margin::ZERO })).show_inside(ui, |ui| rows(ui, one, &mut open.search, world, &mut queue));
        egui::CentralPanel::default().frame(egui::Frame::NONE).show_inside(ui, |ui| one.draw(ui, world, focused));
        if one.now != before {
            let held = one.held.get_or_insert(before.clone());
            follow_names(held, &before, &mut one.now);
        }
        one.match_values();
        if one.shared.as_ref() != &one.now {
            one.shared = Arc::new(one.now.clone());
        }
        // Once it's let go of.
        let busy = crate::import_settings::is_dragging_in(ui) || crate::import_settings::is_typing_in(ui) || ui.input(|i| i.pointer.any_down());
        if !busy {
            failed = one.finish(root).err();
        }
        one.show(world);
    }
    let path = open.shown().map(|one| one.path.clone()).unwrap_or_default();
    world.resource_mut::<EditorState>().anim_states = open;
    queue.apply(world);
    if let Some(why) = failed {
        world.resource_mut::<EditorState>().toasts.fail(why);
    }
    match act {
        Some(Act::Show(at)) => {
            let_go(world, root);
            world.resource_mut::<EditorState>().anim_states.shown = at;
        }
        Some(Act::Close(path)) => close(world, root, &path),
        Some(Act::Reveal) => world.resource_mut::<EditorState>().content.reveal(&path),
        None => {}
    }
    if let Some(failed) = property_menu::end_frame(ui.ctx()) {
        world.resource_mut::<EditorState>().toasts.fail(failed);
    }
}

/// A value or state renamed is renamed where it's used: blends, tests, the start and the
/// transitions' ends. What's followed are the uses it had in `held` (the file as the edit
/// began), from the name they have in `before` (the last frame) to the one in `now`: typed
/// a letter at a time, they follow each; while a name is empty, they keep the one it had,
/// and one used by another that it's renamed to stays the other's.
fn follow_names(held: &AnimationStates, before: &AnimationStates, now: &mut AnimationStates) {
    let same_shape = |a: &AnimationStates, b: &AnimationStates| {
        a.values.len() == b.values.len()
            && a.states.len() == b.states.len()
            && a.transitions.len() == b.transitions.len()
            && a.transitions.iter().zip(&b.transitions).all(|(a, b)| a.when.len() == b.when.len())
    };
    if !same_shape(held, now) || !same_shape(before, now) {
        return;
    }
    // (name it had, name its uses have, name they're given)
    let renamed = |held: Vec<String>, before: Vec<String>, now: Vec<String>| -> Vec<(String, String, String)> {
        let mut renamed = Vec::new();
        for ((had, was), is) in held.into_iter().zip(before).zip(now) {
            let shown = |name: &String| if name.is_empty() { had.clone() } else { name.clone() };
            let (from, to) = (shown(&was), shown(&is));
            if !had.is_empty() && from != to {
                renamed.push((had, from, to));
            }
        }
        renamed
    };
    let follow = |renamed: &[(String, String, String)], had: &str, used: &mut String| {
        if let Some((_, _, to)) = renamed.iter().find(|(name, from, _)| name == had && from == used) {
            used.clone_from(to);
        }
    };
    let values = |states: &AnimationStates| states.values.iter().map(|value| value.name.clone()).collect::<Vec<_>>();
    let values = renamed(values(held), values(before), values(now));
    let states = |states: &AnimationStates| states.states.iter().map(|state| state.name.clone()).collect::<Vec<_>>();
    let states = renamed(states(held), states(before), states(now));
    if values.is_empty() && states.is_empty() {
        return;
    }
    for (had, state) in held.states.iter().zip(&mut now.states) {
        if let (AnimPlays::Blend { by: had, .. }, AnimPlays::Blend { by, .. }) = (&had.plays, &mut state.plays) {
            follow(&values, had, by);
        }
    }
    follow(&states, &held.start, &mut now.start);
    for (had, way) in held.transitions.iter().zip(&mut now.transitions) {
        follow(&states, &had.from, &mut way.from);
        follow(&states, &had.to, &mut way.to);
        for (had, test) in had.when.iter().zip(&mut way.when) {
            follow(&values, &had.value, &mut test.value);
        }
    }
}

/// The open ones, the shown one lit.
fn strip(ui: &mut egui::Ui, open: &OpenStates) -> Option<Act> {
    let mut act = None;
    ui.horizontal_wrapped(|ui| {
        for (at, one) in open.open.iter().enumerate() {
            let kind = ContentKind::AnimationStates;
            let name = format!("{}  {}", kind.icon(), shown_name(&one.path, Some(kind)));
            let chip = theme::toggle(ui, at == open.shown, name, &one.path);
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

/// What can be done with it: close, find it, play or stop the preview, start it over.
fn bar(ui: &mut egui::Ui, one: &mut OpenFile) -> Option<Act> {
    let mut act = None;
    theme::panel_bar(ui, |ui| {
        if theme::icon_button(ui, icons::X, "Close").clicked() {
            act = Some(Act::Close(one.path.clone()));
        }
        if theme::icon_button(ui, icons::MAGNIFYING_GLASS, "Show in Assets").clicked() {
            act = Some(Act::Reveal);
        }
        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            let (icon, hint) = if one.playing { (icons::PAUSE, "Pause the preview") } else { (icons::PLAY, "Play the preview") };
            if theme::toggle(ui, one.playing, egui::RichText::new(icon).size(15.0), hint).clicked() {
                one.playing ^= true;
            }
            if theme::toggle(ui, false, egui::RichText::new(icons::SKIP_BACK).size(15.0), "Start Over: in its start state again, with the values as they are").clicked() {
                one.start_over += 1;
            }
            let whole = shortcuts::with_keys(ui.ctx(), "See all of it", Key::FocusSelected);
            if theme::toggle(ui, false, egui::RichText::new(icons::CORNERS_OUT).size(15.0), &whole).clicked() {
                one.framed = false;
            }
            ui.separator();
            ui.add(egui::Label::new(egui::RichText::new(&one.path).size(11.5).color(theme::TEXT_DIM)).truncate());
        });
    });
    act
}

/// What's to be known of it first: its file can't be read now, and what doesn't fit.
fn notices(ui: &mut egui::Ui, one: &OpenFile) {
    let warn = |ui: &mut egui::Ui, text: String| drop(ui.add(egui::Label::new(egui::RichText::new(format!("{}  {text}", icons::WARNING)).color(theme::WARNING)).wrap()));
    if let Some(why) = &one.unreadable {
        warn(ui, format!("Its file can't be read now: {why}. Shown as it was; a change here writes over it"));
    }
    for problem in one.now.problems() {
        let mut problem = problem;
        if let Some(first) = problem.get_mut(0..1) {
            first.make_ascii_uppercase();
        }
        warn(ui, problem);
    }
}

/// Its preview, values, states and transitions.
fn rows(ui: &mut egui::Ui, one: &mut OpenFile, search: &mut String, world: &mut World, queue: &mut CommandQueue) {
    let mut options = world.get_resource_or_init::<DetailsViewOptions>().clone();
    let content = &mut world.resource_mut::<EditorState>().into_inner().content;
    let mut files = Files::assets(content);
    let in_browser = content.selected().map(str::to_owned);
    // Thumbnails are drawn while the world is only read.
    let mut thumbs = world.remove_resource::<Thumbnails>();
    let pictures = thumbs.as_mut().zip(world.get_resource::<Assets<Image>>());
    files.library = Library::new(in_browser, pictures);
    let shown = world.get::<ModelLook>(one.look).and_then(|look| look.states.as_ref()).map(|look| (look.state.clone(), look.time));
    let mut commands = Commands::new(queue, world);
    let id = one.path.clone();
    ui.push_id(id, |ui| {
        details::settings(ui, PANEL, search, &mut options, &files, &mut |panel: &mut Panel| {
            preview(panel, one, shown.clone(), &mut commands);
            values(panel, one);
            states(panel, one);
            transitions(panel, one);
            false
        })
    });
    drop(files);
    if let Some(thumbs) = thumbs {
        world.insert_resource(thumbs);
    }
    world.get_resource_or_init::<DetailsViewOptions>().set_if_neq(options);
}

/// The model it's shown on, the state it's in, and its values as sliders (Unreal: the
/// Preview Mesh, and the Anim Preview Editor).
fn preview(panel: &mut Panel, one: &mut OpenFile, shown: Option<(String, f32)>, commands: &mut Commands) {
    panel.section("Preview", "preview model mesh values sliders state playing", |ui, files| {
        details::grid(ui, "states preview", |ui| {
            let hint = "The model it's shown on here, and whose clips are chosen from. The game plays it on any model";
            ui.label("Preview Model").on_hover_text(hint);
            files.model_text_picker(ui, "states preview model", &mut one.now.preview_model, commands);
            ui.end_row();
            if let Some((state, time)) = shown.as_ref().filter(|(state, _)| !state.is_empty()) {
                ui.label("State").on_hover_text("The state it's in now, and seconds in it");
                ui.label(egui::RichText::new(format!("{state}  ·  {time:.2} s")).color(theme::TEXT_DIM));
                ui.end_row();
            }
            for nth in 0..one.values.len() {
                let Some(value) = one.now.values.get(nth) else { continue };
                let hint = "Set here to see what it does; not saved. Game code sets it";
                ui.label(&value.name).on_hover_text(hint);
                let at = &mut one.values[nth].1;
                match value.default {
                    AnimValueKind::Flag(_) => {
                        let mut on = *at != 0.0;
                        if ui.checkbox(&mut on, "").changed() {
                            *at = f32::from(u8::from(on));
                        }
                    }
                    AnimValueKind::Number(_) => {
                        let range = range_of(&one.now, &value.name);
                        ui.add(crate::number_field::slider(ui, at, range, ""));
                    }
                }
                ui.end_row();
            }
        });
    });
}

/// Where a number value's slider goes: round the points of the blends by it and the
/// numbers it's tested against, with 0 and 1.
fn range_of(states: &AnimationStates, name: &str) -> std::ops::RangeInclusive<f32> {
    let mut ends = vec![0.0f32, 1.0];
    for state in &states.states {
        if let AnimPlays::Blend { by, clips } = &state.plays {
            if by == name {
                ends.extend(clips.iter().map(|clip| clip.at));
            }
        }
    }
    for test in states.transitions.iter().flat_map(|way| &way.when).filter(|test| test.value == name) {
        ends.extend(number_of(test.test));
    }
    if let Some(value) = states.values.iter().find(|value| value.name == name) {
        ends.push(default_of(value));
    }
    let (low, high) = ends.iter().filter(|n| n.is_finite()).fold((f32::MAX, f32::MIN), |(low, high), n| (low.min(*n), high.max(*n)));
    let more = (high - low) * 0.25;
    (low.min(0.0))..=(high + more)
}

/// The number a test compares with, if it has one.
fn number_of(test: AnimTest) -> Option<f32> {
    match test {
        AnimTest::Above(n) | AnimTest::Below(n) | AnimTest::AtLeast(n) | AnimTest::AtMost(n) | AnimTest::Is(n) | AnimTest::IsNot(n) => Some(n),
        AnimTest::On | AnimTest::Off => None,
    }
}

/// A name no other of `taken` has: `wanted`, else with a number after it.
fn free_name(wanted: &str, taken: &[&str]) -> String {
    (1..).map(|nth| if nth == 1 { wanted.to_owned() } else { format!("{wanted} {nth}") }).find(|name| !taken.contains(&name.as_str())).unwrap_or_default()
}

/// A small icon button: delete, move up.
fn small(ui: &mut egui::Ui, icon: &str, hint: &str) -> bool {
    ui.add(egui::Button::new(egui::RichText::new(icon).size(13.0).color(theme::TEXT_DIM)).frame(false)).on_hover_text(hint).clicked()
}

fn add_button(ui: &mut egui::Ui, text: &str, hint: &str) -> bool {
    ui.button(format!("{}  {text}", icons::PLUS)).on_hover_text(hint).clicked()
}

/// The values game code sets: each a number or a flag, with what it is as it starts
/// (Unreal: the Animation Blueprint's variables).
fn values(panel: &mut Panel, one: &mut OpenFile) {
    panel.section("Values", "values variables numbers flags default", |ui, _| {
        let mut gone = None;
        egui::Grid::new("states values").num_columns(4).spacing([6.0, 5.0]).show(ui, |ui| {
            for (nth, value) in one.now.values.iter_mut().enumerate() {
                let height = ui.spacing().interact_size.y;
                ui.add_sized([110.0, height], egui::TextEdit::singleline(&mut value.name)).on_hover_text("Its name, as game code sets it");
                let is_flag = matches!(value.default, AnimValueKind::Flag(_));
                let mut kind = is_flag;
                egui::ComboBox::from_id_salt(("value kind", nth)).width(78.0).selected_text(if is_flag { "Flag" } else { "Number" }).show_ui(ui, |ui| {
                    ui.radio_value(&mut kind, false, "Number").on_hover_text("A number, such as how fast it goes");
                    ui.radio_value(&mut kind, true, "Flag").on_hover_text("On or off, such as whether it's hurt");
                });
                if kind != is_flag {
                    value.default = if kind { AnimValueKind::Flag(false) } else { AnimValueKind::Number(0.0) };
                }
                match &mut value.default {
                    AnimValueKind::Number(n) => drop(ui.add(crate::number_field::number(ui, n, 0.05, f32::MIN..=f32::MAX, "")).on_hover_text("What it is as it starts")),
                    AnimValueKind::Flag(on) => drop(ui.checkbox(on, "").on_hover_text("On as it starts")),
                }
                if small(ui, icons::TRASH, "Delete this value") {
                    gone = Some(nth);
                }
                ui.end_row();
            }
        });
        if let Some(nth) = gone {
            one.now.values.remove(nth);
        }
        if add_button(ui, "Add Value", "A number or a flag game code sets, which blends and transitions use") {
            let taken: Vec<&str> = one.now.values.iter().map(|value| value.name.as_str()).collect();
            let name = free_name("Value", &taken);
            one.now.values.push(AnimValue { name, default: AnimValueKind::Number(0.0) });
        }
    });
}

/// What a state plays, said short.
fn plays_note(state: &AnimState) -> String {
    match &state.plays {
        AnimPlays::Clip(clip) if clip.is_empty() => "no clip".into(),
        AnimPlays::Clip(clip) => clip.clone(),
        AnimPlays::Blend { by, .. } => format!("blend by {by}"),
    }
}

/// The states, a list; the chosen one's settings under it.
fn states(panel: &mut Panel, one: &mut OpenFile) {
    panel.section("States", "states clips blend speed loop start again entry", |ui, _| {
        details::grid(ui, "states start", |ui| {
            let names: Vec<String> = one.now.states.iter().map(|state| state.name.clone()).collect();
            let hint = "The state it's in as it starts (else the first)";
            details::field(ui, "Start State", hint, &mut one.now.start, &String::new(), |ui, start| {
                let shown = if start.is_empty() { names.first().map_or("None", String::as_str) } else { start.as_str() };
                egui::ComboBox::from_id_salt("states start").selected_text(shown).show_ui(ui, |ui| {
                    for name in &names {
                        ui.radio_value(start, name.clone(), name);
                    }
                });
            });
        });
        ui.add_space(4.0);
        let start = one.now.states.iter().position(|state| state.name == one.now.start).unwrap_or(0);
        for (nth, state) in one.now.states.iter().enumerate() {
            let icon = if matches!(state.plays, AnimPlays::Blend { .. }) { icons::ARROWS_SPLIT } else { icons::PLAY };
            let note = if nth == start { format!("start · {}", plays_note(state)) } else { plays_note(state) };
            let chosen = one.state == Some(nth);
            let row = theme::Row { depth: 0, open: None, icon, color: theme::kind::MODEL, text: &state.name, note: &note, selected: chosen, faded: false, room: 0.0 };
            if row.show(ui, ui.id().with(("state", nth))).0.clicked() {
                one.state = (!chosen).then_some(nth);
            }
        }
        ui.horizontal(|ui| {
            if add_button(ui, "Add State", "A state: a clip it plays, or a blend of clips by a value") {
                let taken: Vec<&str> = one.now.states.iter().map(|state| state.name.as_str()).collect();
                let name = free_name("State", &taken);
                one.now.states.push(AnimState { name, ..default() });
                one.state = Some(one.now.states.len() - 1);
            }
            if let Some(nth) = one.state.filter(|nth| *nth < one.now.states.len()) {
                if ui.button(format!("{}  Delete", icons::TRASH)).on_hover_text("Delete the chosen state, and the transitions to and from it").clicked() {
                    let name = one.now.states.remove(nth).name;
                    one.now.transitions.retain(|way| way.from != name && way.to != name);
                    one.state = None;
                }
            }
        });
        let Some(state) = one.state.and_then(|nth| one.now.states.get_mut(nth)) else { return };
        ui.add_space(4.0);
        state_rows(ui, state, &one.clips, &one.now.values);
    });
}

/// A choice of one of the Preview Model's clips; typed where there's none to choose from.
fn clip_choice(ui: &mut egui::Ui, id: impl std::hash::Hash, clip: &mut String, clips: &[String]) {
    if clips.is_empty() {
        ui.add(egui::TextEdit::singleline(clip).desired_width(140.0).hint_text("Clip name")).on_hover_text("The clip's name: choose a Preview Model to choose from its clips");
        return;
    }
    let known = clip.is_empty() || clips.contains(clip);
    let shown = if clip.is_empty() { egui::RichText::new("None") } else if known { egui::RichText::new(clip.as_str()) } else { egui::RichText::new(format!("{clip} (not in the model)")).color(theme::WARNING) };
    egui::ComboBox::from_id_salt(id).width(140.0).selected_text(shown).show_ui(ui, |ui| {
        for name in clips {
            ui.radio_value(clip, name.clone(), name);
        }
    });
}

/// A choice of one of the values that are numbers.
fn value_choice(ui: &mut egui::Ui, id: impl std::hash::Hash, chosen: &mut String, values: &[AnimValue], numbers: bool) {
    let known = values.iter().any(|value| value.name == *chosen);
    let shown = if chosen.is_empty() { egui::RichText::new("None") } else if known { egui::RichText::new(chosen.as_str()) } else { egui::RichText::new(chosen.as_str()).color(theme::WARNING) };
    egui::ComboBox::from_id_salt(id).width(110.0).selected_text(shown).show_ui(ui, |ui| {
        for value in values.iter().filter(|value| !numbers || matches!(value.default, AnimValueKind::Number(_))) {
            ui.radio_value(chosen, value.name.clone(), &value.name);
        }
    });
}

/// The chosen state's settings (Unreal: a state's Details, its sequence or blend space
/// player).
fn state_rows(ui: &mut egui::Ui, state: &mut AnimState, clips: &[String], values: &[AnimValue]) {
    details::grid(ui, "state rows", |ui| {
        ui.label("Name").on_hover_text("Its name, as transitions and game code know it");
        ui.add(egui::TextEdit::singleline(&mut state.name).desired_width(f32::INFINITY));
        ui.end_row();
        let blend = matches!(state.plays, AnimPlays::Blend { .. });
        let mut wanted = blend;
        ui.label("Plays").on_hover_text("One clip, or clips blended by a value (Unreal: a blend space)");
        egui::ComboBox::from_id_salt("state plays").selected_text(if blend { "Blend" } else { "Clip" }).show_ui(ui, |ui| {
            ui.radio_value(&mut wanted, false, "Clip").on_hover_text("One clip of the model");
            ui.radio_value(&mut wanted, true, "Blend").on_hover_text("Clips placed along a value, blended by where it is, all in step");
        });
        ui.end_row();
        if wanted != blend {
            state.plays = match &state.plays {
                AnimPlays::Clip(clip) => AnimPlays::Blend { by: values.iter().find(|value| matches!(value.default, AnimValueKind::Number(_))).map(|value| value.name.clone()).unwrap_or_default(), clips: vec![BlendClip { clip: clip.clone(), at: 0.0 }] },
                AnimPlays::Blend { clips, .. } => AnimPlays::Clip(clips.first().map(|clip| clip.clip.clone()).unwrap_or_default()),
            };
        }
        match &mut state.plays {
            AnimPlays::Clip(clip) => {
                ui.label("Clip").on_hover_text("The clip of the model it plays");
                clip_choice(ui, "state clip", clip, clips);
                ui.end_row();
            }
            AnimPlays::Blend { by, .. } => {
                ui.label("Blend By").on_hover_text("The value whose number says how much of each clip shows");
                value_choice(ui, "state blend by", by, values, true);
                ui.end_row();
            }
        }
        let speed_hint = "1 as the clips were made, 2 twice as fast, less than 0 backwards";
        details::field(ui, "Speed", speed_hint, &mut state.speed, &1.0, |ui, speed| drop(ui.add(crate::number_field::number(ui, speed, 0.01, -100.0..=100.0, "×"))));
        details::field(ui, "Loop", "Round again at the end; else it stays at its last frame", &mut state.looping, &true, |ui, on| drop(ui.checkbox(on, "")));
        let again = "Coming back to it while it's still fading out, it starts again from its start rather than going on from where it is";
        details::field(ui, "Start Again On Entry", again, &mut state.start_again, &false, |ui, on| drop(ui.checkbox(on, "")));
    });
    let AnimPlays::Blend { clips: samples, .. } = &mut state.plays else { return };
    ui.add_space(4.0);
    ui.label(egui::RichText::new("Clips along the value").color(theme::TEXT_DIM)).on_hover_text("Each clip at the number where it shows alone; between two, both blend");
    let mut gone = None;
    egui::Grid::new("blend clips").num_columns(3).spacing([6.0, 5.0]).show(ui, |ui| {
        for (nth, sample) in samples.iter_mut().enumerate() {
            clip_choice(ui, ("blend clip", nth), &mut sample.clip, clips);
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("at").color(theme::TEXT_DIM));
                ui.add(crate::number_field::number(ui, &mut sample.at, 0.01, f32::MIN..=f32::MAX, ""));
            });
            if small(ui, icons::TRASH, "Take this clip out of the blend") {
                gone = Some(nth);
            }
            ui.end_row();
        }
    });
    if let Some(nth) = gone {
        samples.remove(nth);
    }
    if add_button(ui, "Add Clip", "Another clip of the blend, further along the value") {
        let at = samples.iter().map(|sample| sample.at).fold(f32::NEG_INFINITY, f32::max);
        samples.push(BlendClip { clip: String::new(), at: if at.is_finite() { at + 1.0 } else { 0.0 } });
    }
}

/// A transition said short: `Idle → Moving`.
fn way_text(way: &AnimTransition) -> String {
    let from = if way.from.is_empty() { ANY } else { way.from.as_str() };
    format!("{from}  {}  {}", icons::ARROW_RIGHT, way.to)
}

/// The transitions, in the order they're tried; the chosen one's settings under them.
fn transitions(panel: &mut Panel, one: &mut OpenFile) {
    panel.section("Transitions", "transitions rules tests conditions blend time duration at end any state order", |ui, _| {
        for (nth, way) in one.now.transitions.iter().enumerate() {
            let chosen = one.way == Some(nth);
            let tests = match (way.when.len(), way.at_end) {
                (0, false) => "always".to_owned(),
                (0, true) => "at clip end".to_owned(),
                (n, end) => format!("{n} test{}{}", if n == 1 { "" } else { "s" }, if end { ", at end" } else { "" }),
            };
            let note = format!("{tests} · {:.2} s", way.blend);
            let text = way_text(way);
            let row = theme::Row { depth: 0, open: None, icon: icons::FLOW_ARROW, color: theme::kind::MODEL, text: &text, note: &note, selected: chosen, faded: false, room: 0.0 };
            if row.show(ui, ui.id().with(("way", nth))).0.clicked() {
                one.way = (!chosen).then_some(nth);
            }
        }
        if one.now.transitions.is_empty() {
            ui.weak("None yet: a state stays as it is until one leaves it.");
        }
        ui.horizontal(|ui| {
            if add_button(ui, "Add Transition", "A way from one state to another, when its tests hold") {
                let from = one.state.and_then(|nth| one.now.states.get(nth)).map(|state| state.name.clone()).unwrap_or_default();
                let to = one.now.states.iter().map(|state| state.name.clone()).find(|name| *name != from).unwrap_or_default();
                one.now.transitions.push(AnimTransition { from, to, ..default() });
                one.way = Some(one.now.transitions.len() - 1);
            }
            let Some(nth) = one.way.filter(|nth| *nth < one.now.transitions.len()) else { return };
            if nth > 0 && ui.button(format!("{}  Move Up", icons::ARROW_UP)).on_hover_text("Tried before the one above it: the first that holds is taken").clicked() {
                one.now.transitions.swap(nth, nth - 1);
                one.way = Some(nth - 1);
            }
            if ui.button(format!("{}  Delete", icons::TRASH)).on_hover_text("Delete the chosen transition").clicked() {
                one.now.transitions.remove(nth);
                one.way = None;
            }
        });
        let names: Vec<String> = one.now.states.iter().map(|state| state.name.clone()).collect();
        let Some(way) = one.way.and_then(|nth| one.now.transitions.get_mut(nth)) else { return };
        ui.add_space(4.0);
        way_rows(ui, way, &names, &one.now.values);
    });
}

/// The chosen transition's settings (Unreal: a transition's rule and Details).
fn way_rows(ui: &mut egui::Ui, way: &mut AnimTransition, names: &[String], values: &[AnimValue]) {
    details::grid(ui, "way rows", |ui| {
        let state_choice = |ui: &mut egui::Ui, id: &str, end: &mut String, any: bool| {
            let shown = if end.is_empty() { if any { ANY } else { "None" } } else { end.as_str() };
            egui::ComboBox::from_id_salt(id).selected_text(shown).show_ui(ui, |ui| {
                if any {
                    ui.radio_value(end, String::new(), ANY).on_hover_text("From whichever state it's in but the one it goes to");
                }
                for name in names {
                    ui.radio_value(end, name.clone(), name);
                }
            });
        };
        ui.label("From").on_hover_text("The state it leaves; Any State for whichever it's in");
        state_choice(ui, "way from", &mut way.from, true);
        ui.end_row();
        ui.label("To").on_hover_text("The state it goes to");
        state_choice(ui, "way to", &mut way.to, false);
        ui.end_row();
        details::field(ui, "Blend Time", "Seconds the two blend", &mut way.blend, &0.2, |ui, blend| drop(ui.add(crate::number_field::number(ui, blend, 0.01, 0.0..=60.0, "s"))));
        let end = "Only once the clip of the state it leaves has no more than the blend time to go (each time round, if it loops)";
        details::field(ui, "At Clip End", end, &mut way.at_end, &false, |ui, on| drop(ui.checkbox(on, "")));
    });
    ui.add_space(4.0);
    ui.label(egui::RichText::new("Tests, which must all hold").color(theme::TEXT_DIM)).on_hover_text("Of the values game code sets; a flag is 1 when on");
    let mut gone = None;
    egui::Grid::new("way tests").num_columns(4).spacing([6.0, 5.0]).show(ui, |ui| {
        for (nth, test) in way.when.iter_mut().enumerate() {
            value_choice(ui, ("test value", nth), &mut test.value, values, false);
            test_choice(ui, nth, &mut test.test);
            match &mut test.test {
                AnimTest::Above(n) | AnimTest::Below(n) | AnimTest::AtLeast(n) | AnimTest::AtMost(n) | AnimTest::Is(n) | AnimTest::IsNot(n) => {
                    ui.add(crate::number_field::number(ui, n, 0.01, f32::MIN..=f32::MAX, ""));
                }
                AnimTest::On | AnimTest::Off => drop(ui.label("")),
            }
            if small(ui, icons::TRASH, "Delete this test") {
                gone = Some(nth);
            }
            ui.end_row();
        }
    });
    if let Some(nth) = gone {
        way.when.remove(nth);
    }
    if add_button(ui, "Add Test", "A test of a value that must hold too") {
        let value = values.first().map(|value| value.name.clone()).unwrap_or_default();
        let test = match values.first().map(|value| value.default) {
            Some(AnimValueKind::Flag(_)) => AnimTest::On,
            _ => AnimTest::Above(0.0),
        };
        way.when.push(AnimCondition { value, test });
    }
}

/// How a test compares: a dropdown with radio buttons, the number kept.
fn test_choice(ui: &mut egui::Ui, nth: usize, test: &mut AnimTest) {
    let n = number_of(*test).unwrap_or(0.0);
    let all = [
        (AnimTest::Above(n), "Above", ">"),
        (AnimTest::Below(n), "Below", "<"),
        (AnimTest::AtLeast(n), "At Least", "≥"),
        (AnimTest::AtMost(n), "At Most", "≤"),
        (AnimTest::Is(n), "Is", "="),
        (AnimTest::IsNot(n), "Is Not", "≠"),
        (AnimTest::On, "On", "a flag that's on"),
        (AnimTest::Off, "Off", "a flag that's off"),
    ];
    let name = all.iter().find(|(kind, ..)| std::mem::discriminant(kind) == std::mem::discriminant(test)).map_or("", |(_, name, _)| *name);
    egui::ComboBox::from_id_salt(("test kind", nth)).width(80.0).selected_text(name).show_ui(ui, |ui| {
        for (kind, name, hint) in all {
            let on = std::mem::discriminant(&kind) == std::mem::discriminant(test);
            if ui.radio(on, name).on_hover_text(hint).clicked() {
                *test = kind;
            }
        }
    });
}

// ---------------------------------------------------------------------------
// The preview
// ---------------------------------------------------------------------------

impl OpenFile {
    /// Draws its preview where `ui` has room, and takes the mouse there.
    fn draw(&mut self, ui: &mut egui::Ui, world: &mut World, focused: bool) {
        let (rect, picture) = ui.allocate_exact_size(ui.available_size(), egui::Sense::click_and_drag());
        let Some(mut look) = world.get::<ModelLook>(self.look).cloned() else { return };
        ui.painter().rect_filled(rect, 0.0, theme::BG_THUMB);
        let centre = |text: &str| {
            ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, text, egui::FontId::proportional(13.0), theme::TEXT_DIM);
        };
        if self.now.preview_model.is_empty() {
            centre("Choose a Preview Model to see it played");
            look.size = UVec2::ZERO;
        } else {
            let pixels = (rect.size() * ui.ctx().pixels_per_point()).round();
            look.size = UVec2::new(pixels.x.max(1.0) as u32, pixels.y.max(1.0) as u32).min(UVec2::splat(8192));
            let at = world.get::<LookedAt>(self.look);
            match (&self.picture, at.is_some_and(|at| at.failed)) {
                (_, true) => centre("Its Preview Model can't be read"),
                (Some((_, texture)), _) => drop(ui.painter().image(*texture, rect, egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)), egui::Color32::WHITE)),
                (None, _) => centre("Reading…"),
            }
            if let (false, Some(facts)) = (self.framed, at.and_then(|at| at.facts.clone())) {
                look.frame(facts.low, facts.high);
                self.framed = true;
            }
            if let Some(state) = look.states.as_ref().filter(|states| !states.state.is_empty()) {
                let text = format!("{}  {}", icons::PERSON_SIMPLE_WALK, state.state);
                ui.painter().text(rect.left_top() + egui::vec2(10.0, 10.0), egui::Align2::LEFT_TOP, text, theme::bold(13.0), theme::TEXT);
            }
        }
        self.mouse(ui, &picture, &mut look);
        if focused && !ui.ctx().wants_keyboard_input() && shortcuts::keymap(ui.ctx()).consume(Key::FocusSelected, ui.ctx()) {
            self.framed = false;
        }
        if let Some(mut at) = world.get_mut::<ModelLook>(self.look) {
            at.set_if_neq(look);
        }
    }

    /// Left or right drags turn the camera around it, the middle button moves it, the
    /// wheel zooms (as the Model tab's).
    fn mouse(&mut self, ui: &egui::Ui, picture: &egui::Response, look: &mut ModelLook) {
        use egui::PointerButton::{Middle, Primary, Secondary};
        let rect = picture.rect;
        let pointer = ui.input(|i| i.pointer.clone());
        let over = pointer.hover_pos().filter(|at| rect.contains(*at) && ui.ctx().layer_id_at(*at) == Some(ui.layer_id()));
        if over.is_some() {
            look.zoom(ui.input(|i| i.smooth_scroll_delta.y) / 50.0);
        }
        if ui.ctx().dragged_id().is_some_and(|id| id != picture.id) {
            self.drag = None;
            return;
        }
        if over.is_some() && pointer.any_pressed() {
            self.drag = Some(if pointer.button_pressed(Middle) { Drag::Pan } else { Drag::Press(0.0) });
        }
        let Some(drag) = &mut self.drag else { return };
        let by = pointer.delta();
        if let Drag::Press(moved) = drag {
            *moved += by.length();
            if *moved > CLICK {
                *drag = Drag::Orbit;
            }
        }
        let share = Vec2::new(by.x, by.y) / rect.height().max(1.0);
        match drag {
            Drag::Orbit => look.orbit(share),
            Drag::Pan => look.pan(share),
            Drag::Press(_) => {}
        }
        if ![Primary, Secondary, Middle].into_iter().any(|button| pointer.button_down(button)) {
            self.drag = None;
        }
    }

    /// Has the preview play it as it is now, with the preview's values, on its Preview
    /// Model.
    fn show(&self, world: &mut World) {
        if let Some(mut view) = world.get_mut::<ModelView>(self.look).filter(|view| view.model != self.now.preview_model) {
            view.model.clone_from(&self.now.preview_model);
        }
        let Some(mut look) = world.get::<ModelLook>(self.look).cloned() else { return };
        // (The state it's in is the look's to say.)
        let states = look.states.get_or_insert_with(|| StatesLook::new(self.shared.clone()));
        if !Arc::ptr_eq(&states.states, &self.shared) {
            states.states = self.shared.clone();
        }
        (states.values, states.playing, states.start_over) = (self.values.clone(), self.playing, self.start_over);
        if let Some(mut at) = world.get_mut::<ModelLook>(self.look) {
            at.set_if_neq(look);
        }
    }
}

#[cfg(test)]
#[path = "states_tab_tests.rs"]
mod tests;
