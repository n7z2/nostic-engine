//! Data files opened in the editor: the **Data File** tab, its settings the same
//! rows as Properties' for a class (`details::field_rows`), each with its own undo
//! steps and unsaved mark. Unreal: a data asset's editor; ours is a tab beside
//! Properties with the open ones in a strip at its top (rule 15).
//!
//! - Opened by a double click in Assets, its menu, or a picker's button. One that
//!   can't be read isn't, and says why.
//! - Only the text of what's edited changes in the file (`DataText`): comments, its
//!   layout and what the game no longer knows stay, also where the kind is gone.
//! - While the tab has the keys (clicked last), Save Level's keys save it, and Undo
//!   and Redo are its own.
//! - The game sees an edit at the next Play without a save, and while playing as soon
//!   as it's done; it's the asset's, so it stays after Stop.
//! - A file changed outside is shown as it is now; with unsaved edits here, the
//!   person chooses. What can't be read is never written over.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use bevy::{ecs::world::CommandQueue, prelude::*, window::WindowFocused};
use bevy_egui::egui;
use nos_engine::{
    actor::{read_data_again, DataAssets, DataRegistry, DataText, FieldList},
    prelude::*,
};
use ron::Value;

use crate::{
    asset_picker::Library,
    content::{after_move, ContentKind},
    details::{self, is_playing, Files, Panel},
    details_view::DetailsViewOptions,
    layout::EditorTab,
    property_menu,
    references::{self, is_in, NotPaths},
    theme::{self, icons},
    thumbs::Thumbnails,
    ui::{assets_root, EditorState},
};

/// How often the open ones' files are looked at, in seconds.
const LOOK_EVERY: f32 = 1.0;

pub fn build(app: &mut App) {
    app.add_systems(OnExit(EngineMode::Editing), hand_over)
        .add_systems(Update, (follow_files, (show_to_game, crate::table_tab::show_to_game, crate::curve_tab::show_to_game, crate::physics_material_tab::show_to_game).run_if(in_state(EngineMode::Playing)), crate::table_tab::take_chosen_export).chain());
}

/// A text to go back (or on) to, and what that undoes.
#[derive(Clone)]
struct Step {
    label: String,
    text: DataText,
}

/// What became of an open one's file outside the editor, where that can't be taken
/// over.
type Outside = crate::document::Outside<DataText>;

/// An open data asset.
struct Document {
    /// Its file's path in `assets/`.
    path: String,
    now: DataText,
    /// As the file was when it was last read or written.
    saved: DataText,
    /// The file isn't there any more.
    gone: bool,
    outside: Option<Outside>,
    undo: Vec<Step>,
    redo: Vec<Step>,
    /// The settings being dragged or typed into: all of that is one step.
    editing: Option<Vec<String>>,
    /// The text the game that's playing has read.
    played: String,
}

/// Settings changed at once, with their new values (none: the default).
type Changes = Vec<(String, Option<Value>)>;

impl Document {
    fn open(root: &Path, path: &str) -> Result<Self, String> {
        let text = std::fs::read_to_string(root.join(path)).map_err(|e| e.to_string())?;
        let saved = DataText::from_text(text)?;
        Ok(Self {
            path: path.to_owned(),
            now: saved.clone(),
            played: saved.text().to_owned(),
            saved,
            gone: false,
            outside: None,
            undo: Vec::new(),
            redo: Vec::new(),
            editing: None,
        })
    }

    /// Its name, as Assets shows it.
    fn name(&self) -> String {
        name_of(&self.path)
    }

    fn unsaved(&self) -> bool {
        self.now.text() != self.saved.text()
    }

    fn can_save(&self) -> bool {
        self.unsaved() || self.gone
    }

    fn add_step(&mut self, label: String, before: DataText) {
        self.undo.push(Step { label, text: before });
        if self.undo.len() > crate::document::STEPS {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    /// Does `changes` as one step called `label`, or as part of the last one while
    /// the same settings are still being dragged or typed into.
    fn change(&mut self, changes: &Changes, label: String) -> Result<(), String> {
        let mut new = self.now.clone();
        for (name, value) in changes {
            new.set(name, value.as_ref())?;
        }
        // Back at what's saved, however it's reached: the file as it's written.
        if (new.kind(), new.fields()) == (self.saved.kind(), self.saved.fields()) {
            new = self.saved.clone();
        }
        if new == self.now {
            return Ok(());
        }
        let names: Vec<String> = changes.iter().map(|(name, _)| name.clone()).collect();
        let before = std::mem::replace(&mut self.now, new);
        if self.editing.as_ref() != Some(&names) {
            self.add_step(label, before);
            self.editing = Some(names);
        }
        Ok(())
    }

    /// Nothing is dragged or typed into any more: the next edit is another step, and
    /// one that came back to where it began is none.
    fn end_edit(&mut self) {
        if self.editing.take().is_some() && self.undo.last().is_some_and(|step| step.text == self.now) {
            self.undo.pop();
        }
    }

    /// Goes a step back, or on again. Not while something is being dragged.
    fn undo_or_redo(&mut self, redo: bool) {
        if self.editing.is_some() {
            return;
        }
        let (from, to) = if redo { (&mut self.redo, &mut self.undo) } else { (&mut self.undo, &mut self.redo) };
        if let Some(step) = from.pop() {
            let before = std::mem::replace(&mut self.now, step.text);
            to.push(Step { label: step.label, text: before });
        }
    }

    /// Goes back to what's saved, as a step of its own.
    fn go_back_to_saved(&mut self) {
        self.end_edit();
        if self.unsaved() {
            let before = std::mem::replace(&mut self.now, self.saved.clone());
            self.add_step("Back to the Saved File".into(), before);
        }
    }

    /// Shows what the file says now instead, as a step of its own.
    fn use_files(&mut self, file: DataText) {
        self.editing = None;
        let before = std::mem::replace(&mut self.now, file.clone());
        self.add_step("Change of the File".into(), before);
        (self.saved, self.outside) = (file, None);
    }

    /// Looks whether its file was changed or deleted outside the editor. Gives true if
    /// it shows what the file says now.
    fn look(&mut self, root: &Path) -> bool {
        let text = match std::fs::read_to_string(root.join(&self.path)) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                (self.gone, self.outside) = (true, None);
                return false;
            }
            Err(e) => {
                self.outside = Some(Outside::Unreadable(e.to_string()));
                return false;
            }
        };
        self.gone = false;
        if text == self.saved.text() {
            self.outside = None;
            return false;
        }
        match DataText::from_text(text) {
            Err(why) => self.outside = Some(Outside::Unreadable(why)),
            Ok(file) if file == self.now => (self.saved, self.outside) = (file, None),
            Ok(file) if self.unsaved() => self.outside = Some(Outside::Changed(file)),
            Ok(file) => {
                self.use_files(file);
                return true;
            }
        }
        false
    }

    /// Writes its file, unless that says something else by now.
    fn save(&mut self, root: &Path) -> Result<(), String> {
        self.look(root);
        match &self.outside {
            Some(Outside::Unreadable(why)) => return Err(format!("{} isn't written over, as it can't be read now: {why}", self.path)),
            Some(Outside::Changed(_)) => return Err(format!("{} was changed outside the editor: choose which to keep in the Data File tab", self.path)),
            None => {}
        }
        self.now.save(&root.join(&self.path)).map_err(|why| format!("Couldn't save {}: {why}", self.path))?;
        (self.saved, self.gone) = (self.now.clone(), false);
        self.end_edit();
        Ok(())
    }

    /// `correct` done to its text, the saved one and every step.
    fn correct(&mut self, correct: impl Fn(&str) -> String) {
        let texts = self.undo.iter_mut().chain(&mut self.redo).map(|step| &mut step.text);
        for text in texts.chain([&mut self.now, &mut self.saved]) {
            let new = correct(text.text());
            if new != text.text() {
                if let Ok(new) = DataText::from_text(new) {
                    *text = new;
                }
            }
        }
    }
}

fn name_of(path: &str) -> String {
    crate::content::shown_name(path, Some(ContentKind::Data))
}

/// The data files open in the editor: the data assets of the Data File tab, the data
/// tables of the Data Table tab (`tables`), the curves of the Curve tab (`curves`) and the
/// physics materials of the Physics Material tab (`physics_materials`).
/// What's asked of them all (what's unsaved, Save All, the keys for Save, Undo and Redo)
/// is asked here.
#[derive(Default)]
pub struct OpenDataAssets {
    /// The data tables open in the Data Table tab.
    pub tables: crate::table_tab::OpenTables,
    /// The curves open in the Curve tab.
    pub curves: crate::curve_tab::OpenCurves,
    /// The physics materials open in the Physics Material tab.
    pub physics_materials: crate::physics_material_tab::OpenPhysicsMaterials,
    open: Vec<Document>,
    /// The one shown, of `open`.
    shown: usize,
    search: String,
    /// The tab was clicked last: Save, Undo and Redo are its own.
    focused: bool,
    /// Closing this one asks about its changes.
    closing: Option<String>,
}

/// What the menus and the status bar need to know of them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DataNow {
    /// The keys for Save, Undo and Redo are the shown one's.
    pub keys: bool,
    /// The shown one's name; none if none is open.
    pub shown: Option<String>,
    pub can_save: bool,
    pub undo: Option<String>,
    pub redo: Option<String>,
    /// The names of those with unsaved changes.
    pub unsaved: Vec<String>,
}

impl OpenDataAssets {
    fn find(&mut self, path: &str) -> Option<&mut Document> {
        self.open.iter_mut().find(|one| one.path == path)
    }

    fn shown(&self) -> Option<&Document> {
        self.open.get(self.shown)
    }

    /// Of the shown data asset, or of the shown data table, curve or physics material while its tab has the
    /// keys; the unsaved ones of all.
    pub fn now(&self) -> DataNow {
        let (own, tables, curves, physics) = (self.own_now(), self.tables.now(), self.curves.now(), self.physics_materials.now());
        let mut now = [&tables, &curves, &physics].into_iter().find(|tab| tab.keys).unwrap_or(&own).clone();
        now.unsaved = own.unsaved.into_iter().chain(tables.unsaved).chain(curves.unsaved).chain(physics.unsaved).collect();
        now
    }

    fn own_now(&self) -> DataNow {
        let shown = self.shown();
        DataNow {
            keys: self.focused && shown.is_some(),
            shown: shown.map(Document::name),
            can_save: shown.is_some_and(Document::can_save),
            undo: shown.and_then(|one| Some(one.undo.last()?.label.clone())),
            redo: shown.and_then(|one| Some(one.redo.last()?.label.clone())),
            unsaved: self.open.iter().filter(|one| one.unsaved()).map(Document::name).collect(),
        }
    }

    /// Whether a data asset of the Data File tab has unsaved changes (the tables': `tables`).
    pub fn has_unsaved(&self) -> bool {
        self.open.iter().any(Document::unsaved)
    }

    /// Those with unsaved changes, data assets, tables and curves: their paths and their
    /// texts as they are now.
    pub fn unsaved_texts(&self) -> BTreeMap<String, String> {
        let unsaved = self.open.iter().filter(|one| one.unsaved());
        let mut texts: BTreeMap<String, String> = unsaved.map(|one| (one.path.clone(), one.now.text().to_owned())).collect();
        texts.extend(self.tables.unsaved_texts());
        texts.extend(self.curves.unsaved_texts());
        texts.extend(self.physics_materials.unsaved_texts());
        texts
    }

    /// The paths of those with unsaved changes, data assets, tables and curves.
    pub fn unsaved_paths(&self) -> Vec<String> {
        let own = self.open.iter().filter(|one| one.unsaved()).map(|one| one.path.clone());
        own.chain(self.tables.unsaved_paths()).chain(self.curves.unsaved_paths()).chain(self.physics_materials.unsaved_paths()).collect()
    }

    /// Whether the keys are the shown data asset's, or the shown data table's or curve's.
    pub fn has_keys(&self) -> bool {
        self.focused && self.shown().is_some() || self.tables.has_keys() || self.curves.has_keys() || self.physics_materials.has_keys()
    }

    /// Something else was clicked: none of the three tabs has the keys.
    pub fn lose_keys(&mut self) {
        self.focused = false;
        self.tables.lose_keys();
        self.curves.lose_keys();
        self.physics_materials.lose_keys();
    }

    /// The tab isn't drawn: its question goes too.
    pub fn not_drawn(&mut self) {
        (self.focused, self.closing) = (false, None);
        self.open.iter_mut().for_each(Document::end_edit);
    }

    /// They show what's saved again, for an editor that closes without saving.
    pub fn forget_changes(&mut self) {
        self.open.iter_mut().for_each(Document::go_back_to_saved);
        self.tables.forget_changes();
        self.curves.forget_changes();
        self.physics_materials.forget_changes();
    }

    fn close(&mut self, path: &str) {
        let Some(at) = self.open.iter().position(|one| one.path == path) else { return };
        self.open.remove(at);
        if self.shown > at || self.shown == self.open.len() {
            self.shown = self.shown.saturating_sub(1);
        }
    }

    /// Saves all with unsaved changes. Gives the names of those saved, and why not for
    /// the others.
    pub fn save_all(&mut self, root: &Path) -> (Vec<String>, Vec<String>) {
        let (mut saved, mut failed) = (Vec::new(), Vec::new());
        for one in self.open.iter_mut().filter(|one| one.unsaved()) {
            match one.save(root) {
                Ok(()) => saved.push(one.name()),
                Err(why) => failed.push(why),
            }
        }
        for (names, why_not) in [self.tables.save_all(root), self.curves.save_all(root), self.physics_materials.save_all(root)] {
            saved.extend(names);
            failed.extend(why_not);
        }
        (saved, failed)
    }
}

/// Where the files are: where the game reads them from.
pub(crate) fn root(assets: Option<&DataAssets>) -> PathBuf {
    assets.map_or_else(assets_root, DataAssets::folder)
}

/// Opens the data asset at `path` in `assets/` in the Data File tab, or shows it if it's
/// open; says why if it can't be read.
pub fn open(world: &mut World, path: &str) {
    let root = root(world.get_resource());
    let state = &mut *world.resource_mut::<EditorState>();
    if state.data.find(path).is_none() {
        match Document::open(&root, path) {
            Ok(one) => state.data.open.push(one),
            Err(why) => {
                state.toasts.push(crate::toast::ToastKind::Fail, format!("Couldn't open {path}"), why);
                return;
            }
        }
    }
    state.data.shown = state.data.open.iter().position(|one| one.path == path).unwrap_or(0);
    // Shown, it has the keys.
    state.level_has_keys();
    state.data.focused = true;
    state.content.lose_keys();
    state.open_tab = Some(EditorTab::DataAsset);
}

/// Save Data File: the one shown (the data table, curve or physics material shown while its tab has the keys). With
/// nothing to save (its tab has Save Level's keys), says so where the level has unsaved
/// changes, which the person may have meant.
pub fn save_shown(world: &mut World) {
    if world.resource::<EditorState>().data.tables.has_keys() {
        return crate::table_tab::save_shown(world);
    }
    if world.resource::<EditorState>().data.curves.has_keys() {
        return crate::curve_tab::save_shown(world);
    }
    if world.resource::<EditorState>().data.physics_materials.has_keys() {
        return crate::physics_material_tab::save_shown(world);
    }
    let data = &world.resource::<EditorState>().data;
    let Some((path, name, can_save)) = data.shown().map(|one| (one.path.clone(), one.name(), one.can_save())) else { return };
    if can_save {
        save(world, &path);
        return;
    }
    let level_unsaved = world.get_resource::<crate::history::EditorHistory>().is_some_and(|history| history.unsaved());
    if level_unsaved && !is_playing(world) {
        let toasts = &mut world.resource_mut::<EditorState>().into_inner().toasts;
        toasts.push(crate::toast::ToastKind::Info, format!("{name} has no unsaved changes"), "The level has, and isn't saved: click in it first, or File > Save Level");
    }
}

/// Saves the one at `path`; gives whether it could. A game that's playing reads it.
fn save(world: &mut World, path: &str) -> bool {
    let (playing, root) = (is_playing(world), root(world.get_resource()));
    let state = &mut *world.resource_mut::<EditorState>();
    let Some(one) = state.data.find(path) else { return false };
    let was_gone = one.gone;
    let result = one.save(&root);
    let text = one.now.text().to_owned();
    let name = one.name();
    if was_gone {
        state.content.look_again();
    }
    let saved = result.is_ok();
    state.toasts.result(result.map(|()| format!("Saved {name}")));
    if saved && playing {
        tell_game(world, path, text);
    }
    saved
}

/// Save All's part here: those with unsaved changes, and the tables'.
pub fn save_all(world: &mut World) {
    let data = &world.resource::<EditorState>().data;
    for path in data.open.iter().filter(|one| one.unsaved()).map(|one| one.path.clone()).collect::<Vec<_>>() {
        save(world, &path);
    }
    crate::table_tab::save_all(world);
    crate::curve_tab::save_all(world);
    crate::physics_material_tab::save_all(world);
}

/// Undo or Redo while the tab has the keys (or the Data Table, Curve or Physics Material tab).
pub fn undo_or_redo(world: &mut World, redo: bool) {
    if world.resource::<EditorState>().data.tables.has_keys() {
        return crate::table_tab::undo_or_redo(world, redo);
    }
    if world.resource::<EditorState>().data.curves.has_keys() {
        return crate::curve_tab::undo_or_redo(world, redo);
    }
    if world.resource::<EditorState>().data.physics_materials.has_keys() {
        return crate::physics_material_tab::undo_or_redo(world, redo);
    }
    let data = &mut world.resource_mut::<EditorState>().into_inner().data;
    if let Some(one) = data.open.get_mut(data.shown) {
        one.undo_or_redo(redo);
    }
}

// ---------------------------------------------------------------------------
// The game, and the files
// ---------------------------------------------------------------------------

/// Play starts: it reads those with unsaved changes as they are here.
fn hand_over(world: &mut World) {
    let Some(mut state) = world.get_resource_mut::<EditorState>() else { return };
    state.data.lose_keys();
    state.data.tables.hand_over();
    state.data.curves.hand_over();
    state.data.physics_materials.hand_over();
    let unsaved = state.data.unsaved_texts();
    for one in &mut state.data.open {
        one.end_edit();
        one.played = one.now.text().to_owned();
    }
    if let Some(mut assets) = world.get_resource_mut::<DataAssets>() {
        assets.read_instead(unsaved);
    }
}

/// While playing: what changed here, once it's let go of.
fn show_to_game(world: &mut World) {
    let Some(state) = world.get_resource::<EditorState>() else { return };
    let changed = |one: &&Document| one.editing.is_none() && one.played != one.now.text();
    let changed: Vec<_> = state.data.open.iter().filter(changed).map(|one| (one.path.clone(), one.now.text().to_owned())).collect();
    for (path, text) in changed {
        tell_game(world, &path, text);
    }
}

/// Has the game that's playing read `text` for the data asset at `path`.
fn tell_game(world: &mut World, path: &str, text: String) {
    read_data_again(world, path, &text);
    if let Some(one) = world.resource_mut::<EditorState>().data.find(path) {
        one.played = text;
    }
}

/// Looks every moment, and as the editor's window comes back, whether an open one's
/// file was changed outside.
fn follow_files(
    mut state: ResMut<EditorState>,
    assets: Option<Res<DataAssets>>,
    time: Res<Time<Real>>,
    mut focus: EventReader<WindowFocused>,
    mut since: Local<f32>,
) {
    *since += time.delta_secs();
    if focus.read().count() == 0 && *since < LOOK_EVERY || state.data.open.is_empty() {
        return;
    }
    *since = 0.0;
    look_at_files(&mut state, &root(assets.as_deref()));
}

fn look_at_files(state: &mut EditorState, root: &Path) {
    for one in &mut state.data.open {
        if one.look(root) {
            state.toasts.info(format!("{} was changed outside the editor, and is shown as it is now", one.path));
        }
    }
}

/// After a file or folder of `assets/` was moved or renamed here: the open ones follow
/// it, and what they name.
pub fn follow_move(world: &mut World, from: &str, to: &str) {
    retarget(world, from, to);
    for one in &mut world.resource_mut::<EditorState>().data.open {
        if let Some(path) = after_move(&one.path, from, to) {
            one.path = path;
        }
    }
}

/// The open ones name `to` where they named `from`, as their files do now. Gives how
/// many with unsaved changes did.
pub fn retarget(world: &mut World, from: &str, to: &str) -> usize {
    let not = NotPaths::of(world);
    let mut changed = 0;
    for one in &mut world.resource_mut::<EditorState>().data.open {
        let (path, before) = (one.path.clone(), one.now.clone());
        one.correct(|text| references::retarget(&path, text, from, to, &not));
        changed += usize::from(one.unsaved() && one.now != before);
    }
    changed
}

/// Closes those that were deleted: `path`, or in the folder `path`.
pub fn close_deleted(world: &mut World, path: &str) {
    let data = &mut world.resource_mut::<EditorState>().into_inner().data;
    for gone in data.open.iter().map(|one| one.path.clone()).filter(|one| is_in(one, path)).collect::<Vec<_>>() {
        data.close(&gone);
    }
}

// ---------------------------------------------------------------------------
// The tab
// ---------------------------------------------------------------------------

/// This panel's name for what's kept between frames (`property_menu`, `details_view`).
const PANEL: &str = "data file";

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

/// The Data File tab.
pub fn data_tab(ui: &mut egui::Ui, world: &mut World) {
    property_menu::start_frame_of(ui.ctx(), PANEL, || world.get_resource_mut::<bevy_egui::EguiClipboard>()?.get_text());
    let mut data = std::mem::take(&mut world.resource_mut::<EditorState>().data);
    take_focus(ui, &mut data.focused);
    let (mut queue, mut act) = (CommandQueue::default(), None);
    if data.open.is_empty() {
        ui.add_space(24.0);
        ui.vertical_centered(|ui| ui.weak("No data file is open.\nDouble-click one in Assets, or make one with New there."));
    } else {
        act = strip(ui, &data).or(bar(ui, &data, world));
        act = notices(ui, &data, world).or(act);
        rows(ui, &mut data, world, &mut queue);
    }
    world.resource_mut::<EditorState>().data = data;
    queue.apply(world);
    if let Some(act) = act {
        run(world, act);
    }
    ask_to_save(ui.ctx(), world);
    if let Some(failed) = property_menu::end_frame(ui.ctx()) {
        world.resource_mut::<EditorState>().toasts.fail(failed);
    }
}

/// A click in the tab, or on its title above, gives it the keys; one on another panel
/// takes them, as Assets' (`content::focus_and_keys`). The top bar, its menus and the
/// status bar leave them: Edit > Undo and File > Save Data File are for it then.
pub(crate) fn take_focus(ui: &egui::Ui, focused: &mut bool) {
    const TITLE: f32 = 32.0;
    let Some(at) = ui.input(|i| i.pointer.any_pressed().then(|| i.pointer.interact_pos()).flatten()) else { return };
    // Its own menus float above it and don't count; in a window of its own the tab does.
    let floating = ui.ctx().layer_id_at(at).is_some_and(|layer| layer.order != egui::Order::Background && layer != ui.layer_id());
    if floating {
        return;
    }
    let area = ui.max_rect();
    if area.with_min_y(area.top() - TITLE).contains(at) {
        *focused = true;
    } else if ui.ctx().available_rect().contains(at) {
        // What the bars leave: the panels.
        *focused = false;
    }
}

/// After another panel is drawn in `ui`: a click in it takes the keys, also where it
/// floats (a window of its own, the Asset Tray), which [`take_focus`] can't tell from a
/// menu of the tab's. `keeps`: the tab drawn there, whose own keys stay. (Import
/// Settings' and Model's too.)
pub fn lose_keys_to(ui: &egui::Ui, state: &mut EditorState, keeps: EditorTab) {
    let Some(at) = ui.input(|i| i.pointer.any_pressed().then(|| i.pointer.interact_pos()).flatten()) else { return };
    if ui.max_rect().contains(at) && ui.ctx().layer_id_at(at) == Some(ui.layer_id()) {
        if keeps != EditorTab::DataAsset {
            state.data.focused = false;
        }
        if keeps != EditorTab::DataTable {
            state.data.tables.lose_keys();
        }
        if keeps != EditorTab::Curve {
            state.data.curves.lose_keys();
        }
        if keeps != EditorTab::PhysicsMaterial {
            state.data.physics_materials.lose_keys();
        }
        if keeps != EditorTab::ImportSettings {
            state.import_settings.lose_keys();
        }
        if keeps != EditorTab::Model {
            state.models.lose_keys();
        }
        if keeps != EditorTab::Texture {
            state.textures.lose_keys();
        }
        if keeps != EditorTab::Sound {
            state.sounds.lose_keys();
        }
        if keeps != EditorTab::AnimationStates {
            state.anim_states.lose_keys();
        }
        if keeps != EditorTab::Material {
            state.materials.lose_keys();
        }
        if keeps != EditorTab::ParticleSystem {
            state.particle_systems.lose_keys();
        }
        if keeps != EditorTab::Timeline {
            state.timeline.lose_keys();
        }
    }
}

/// The open ones, the shown one lit; unsaved ones have a `*`.
fn strip(ui: &mut egui::Ui, data: &OpenDataAssets) -> Option<Act> {
    let mut act = None;
    ui.horizontal_wrapped(|ui| {
        for (at, one) in data.open.iter().enumerate() {
            let star = if one.unsaved() { "*" } else { "" };
            let name = format!("{}  {}{star}", ContentKind::Data.icon(), one.name());
            let chip = theme::toggle(ui, at == data.shown, name, &format!("{} · {}", one.now.kind(), one.path));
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

/// The shown one's buttons.
fn bar(ui: &mut egui::Ui, data: &OpenDataAssets, world: &World) -> Option<Act> {
    let one = data.shown()?;
    let mut act = None;
    let mut button = |ui: &mut egui::Ui, enabled: bool, icon: &str, hint: &str, why_not: &str, then: Act| {
        let shown = ui.add_enabled_ui(enabled, |ui| theme::icon_button(ui, icon, hint).on_disabled_hover_text(format!("{hint}\n{why_not}"))).inner;
        if shown.clicked() {
            act = Some(then);
        }
    };
    let keys = crate::shortcuts::with_keys(ui.ctx(), "Save", crate::shortcuts::Command::Menu(crate::menu::MenuCommand::SaveLevel));
    let nothing = "Nothing unsaved";
    theme::panel_bar(ui, |ui| {
        button(ui, true, icons::X, "Close", "", Act::Close(one.path.clone()));
        button(ui, !one.gone, icons::MAGNIFYING_GLASS, "Show in Assets", "Its file isn't there any more", Act::Reveal);
        button(ui, one.unsaved(), icons::CLOCK_COUNTER_CLOCKWISE, "Back to the saved file", nothing, Act::GoBack);
        button(ui, one.can_save(), icons::FLOPPY_DISK, &keys, nothing, Act::Save);
        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
            let about = if is_playing(world) { "The game sees changes here as they're made; they stay after Stop." } else { one.path.as_str() };
            ui.add(egui::Label::new(egui::RichText::new(about).size(11.5).color(theme::TEXT_DIM)).truncate());
        });
    });
    act
}

/// What's wrong with the shown one's file or kind.
fn notices(ui: &mut egui::Ui, data: &OpenDataAssets, world: &World) -> Option<Act> {
    let one = data.shown()?;
    let mut act = None;
    if kind_of(world, one.now.kind()).is_none() {
        crate::document::warn(ui, &format!("The game has no kind of data called {}. Was it renamed, or its code not built? What the file says is kept.", one.now.kind()));
    }
    match crate::document::outside_notice(ui, one.outside.as_ref(), one.gone) {
        Some(crate::document::OutsideChoice::UseFiles) => act = Some(Act::UseFiles),
        Some(crate::document::OutsideChoice::KeepMine) => act = Some(Act::KeepMine),
        None => {}
    }
    act
}

fn kind_of<'w>(world: &'w World, kind: &str) -> Option<&'w FieldList> {
    Some(&world.get_resource::<DataRegistry>()?.0.get(kind)?.fields)
}

/// The shown one's settings, and what of its file the game doesn't read.
fn rows(ui: &mut egui::Ui, data: &mut OpenDataAssets, world: &mut World, queue: &mut CommandQueue) {
    let Some(one) = data.open.get_mut(data.shown) else { return };
    let mut options = world.get_resource_or_init::<DetailsViewOptions>().clone();
    let content = &mut world.resource_mut::<EditorState>().into_inner().content;
    let mut files = Files::assets(content);
    let in_browser = content.selected().map(str::to_owned);
    // Thumbnails are drawn while the world is only read.
    let mut thumbs = world.remove_resource::<Thumbnails>();
    let pictures = thumbs.as_mut().zip(world.get_resource::<Assets<Image>>());
    files.library = Library::new(in_browser, pictures);

    let kind = one.now.kind().to_owned();
    let list = kind_of(world, &kind);
    let used = |name: &String, value: &Value| list.is_some_and(|list| list.has(name) && list.fits(name, value));
    let (before, unused): (BTreeMap<_, _>, BTreeMap<_, _>) =
        one.now.fields().clone().into_iter().partition(|(name, value)| used(name, value));
    let mut after = before.clone();
    let mut commands = Commands::new(queue, world);
    let of = egui::Id::new(("data asset", &one.path));
    let mut all = |panel: &mut Panel| {
        if let Some(list) = list {
            panel.data((&kind, list), &mut after, of, &mut commands);
        }
        if !unused.is_empty() {
            panel.section("Not Used", "", |ui, _| unused_rows(ui, &one.now, &unused, list));
        }
        false
    };
    details::settings(ui, PANEL, &mut data.search, &mut options, &files, &mut all);

    let names = before.keys().chain(after.keys().filter(|name| !before.contains_key(*name)));
    let changes: Changes = names.filter(|name| before.get(*name) != after.get(*name)).map(|name| (name.clone(), after.get(name).cloned())).collect();
    let mut problem = None;
    if let (Some(list), [(name, _), others @ ..]) = (list, &changes[..]) {
        let label = match others.len() {
            0 => format!("Edit {}", list.display_name(name)),
            more => format!("Edit {} Settings", more + 1),
        };
        problem = one.change(&changes, label).err();
    }
    let ctx = ui.ctx();
    let busy = ctx.dragged_id().is_some() || ctx.memory(|m| m.focused().is_some()) || ctx.input(|i| i.pointer.any_down());
    if !busy {
        one.end_edit();
    }
    drop(files);
    if let Some(thumbs) = thumbs {
        world.insert_resource(thumbs);
    }
    world.get_resource_or_init::<DetailsViewOptions>().set_if_neq(options);
    if let Some(problem) = problem {
        world.resource_mut::<EditorState>().toasts.fail(problem);
    }
}

/// What the file says that the game doesn't read, as it's written there: a setting it
/// has no more, or a value of another kind than it takes.
fn unused_rows(ui: &mut egui::Ui, file: &DataText, unused: &BTreeMap<String, Value>, list: Option<&FieldList>) {
    ui.add(egui::Label::new(egui::RichText::new("In the file, but not read by the game. Kept as it is.").color(theme::TEXT_DIM)).wrap());
    egui::Grid::new("unused").num_columns(2).show(ui, |ui| {
        for name in unused.keys() {
            let why = match list.is_some_and(|list| list.has(name)) {
                true => "Another kind of value than this setting takes: its default is used",
                false => "The game has no such setting",
            };
            ui.label(name).on_hover_text(why);
            let written = file.written(name).unwrap_or_default();
            ui.add(egui::Label::new(egui::RichText::new(written).color(theme::TEXT_DIM)).truncate()).on_hover_text(written);
            ui.end_row();
        }
    });
}

fn run(world: &mut World, act: Act) {
    let playing = is_playing(world);
    let state = &mut *world.resource_mut::<EditorState>();
    let data = &mut state.data;
    let Some(one) = data.open.get_mut(data.shown) else { return };
    match act {
        Act::Show(at) => data.shown = at,
        Act::Save => save_shown(world),
        Act::Reveal => {
            let path = one.path.clone();
            state.content.reveal(&path);
        }
        Act::GoBack => one.go_back_to_saved(),
        Act::UseFiles => {
            if let Some(Outside::Changed(file)) = one.outside.take() {
                one.use_files(file);
            }
        }
        Act::KeepMine => {
            if let Some(Outside::Changed(file)) = one.outside.take() {
                one.saved = file;
            }
        }
        Act::Close(path) => {
            let Some(one) = data.find(&path) else { return };
            one.end_edit();
            if one.unsaved() {
                data.closing = Some(path);
            } else {
                close(world, &path, playing);
            }
        }
    }
}

/// Closes one without saving; a game that's playing has the file's again.
fn close(world: &mut World, path: &str, playing: bool) {
    let data = &mut world.resource_mut::<EditorState>().into_inner().data;
    let saved = data.find(path).filter(|one| playing && one.played != one.saved.text()).map(|one| one.saved.text().to_owned());
    if let Some(text) = saved {
        tell_game(world, path, text);
    }
    world.resource_mut::<EditorState>().data.close(path);
}

/// "Save the changes?", closing one with some.
fn ask_to_save(ctx: &egui::Context, world: &mut World) {
    let Some(path) = world.resource::<EditorState>().data.closing.clone() else { return };
    let Some(answer) = crate::document::ask_to_save(ctx, "unsaved data file", &name_of(&path)) else { return };
    // Why not, if it can't be saved, is a toast.
    let close_it = match answer {
        crate::document::Answer::Save => save(world, &path),
        crate::document::Answer::DontSave => true,
        crate::document::Answer::Cancel => false,
    };
    if close_it {
        let playing = is_playing(world);
        close(world, &path, playing);
    }
    world.resource_mut::<EditorState>().data.closing = None;
}

#[cfg(test)]
mod tests {
    use bevy::{
        ecs::system::RunSystemOnce,
        input::{keyboard::KeyboardInput, ButtonState},
        window::{PrimaryWindow, WindowCloseRequested},
    };
    use bevy_egui::EguiContext;
    use nos_engine::{
        input_actions::InputActions,
        sound::SoundVolumes,
        testing::{stop, test_app_with},
        widget::WidgetPlugin,
    };

    use super::*;
    use crate::{
        history::EditorHistory,
        layout::EditorLayout,
        menu::{self, MenuCommand, MenuContext},
        ui::{leave_level, Leave, Leaving},
    };

    #[derive(Clone, Debug, serde::Serialize, serde::Deserialize, ClassFields)]
    #[serde(default)]
    struct Item {
        /// As the player reads it.
        name: String,
        weight: f32,
        picture: String,
        goes_with: Vec<DataRef<Item>>,
    }

    impl Default for Item {
        fn default() -> Self {
            Self { name: "Thing".into(), weight: 1.5, picture: String::new(), goes_with: Vec::new() }
        }
    }

    impl GameData for Item {
        fn fields(f: &mut nos_engine::actor::Fields) {
            f.field("picture").asset(nos_engine::actor::AssetKind::Texture);
        }
    }

    const TAPE: &str = "(\n    kind: \"Item\",\n    fields: {\n        // On its label.\n        \"name\": \"Tape\",\n        \"paint\": Red,\n    },\n)\n";
    const PATH: &str = "Items/Tape.data.ron";
    /// The whole editor's window.
    const SCREEN: egui::Vec2 = egui::vec2(1600.0, 900.0);

    /// An editor with a game that has Items, and assets of its own with one file.
    struct Editor {
        app: App,
        root: PathBuf,
        ctx: egui::Context,
        time: f64,
    }

    impl Drop for Editor {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    impl Editor {
        fn new(test: &str) -> Self {
            let root = std::env::temp_dir().join(format!("nos_open_data_{test}_{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
            let mut app = test_app_with(60.0, (WidgetPlugin, crate::camera::play_in_editor_keys));
            app.insert_state(EngineMode::Editing).init_resource::<EditorState>().init_resource::<EditorHistory>();
            app.init_resource::<CurrentLevel>().init_resource::<Events<WindowFocused>>().add_event::<LevelCommand>().add_event::<WindowCloseRequested>().add_data::<Item>();
            build(&mut app);
            app.world_mut().resource_mut::<DataAssets>().read_from(&root);
            let ctx = egui::Context::default();
            ctx.set_fonts(theme::fonts());
            let mut editor = Self { app, root, ctx, time: 0.0 };
            editor.write(PATH, TAPE);
            editor.app.update();
            editor
        }

        fn write(&self, path: &str, text: &str) {
            nos_engine::level::write_safely(&self.root.join(path), text).unwrap();
        }

        fn file(&self, path: &str) -> String {
            std::fs::read_to_string(self.root.join(path)).unwrap()
        }

        fn data(&mut self) -> Mut<'_, OpenDataAssets> {
            self.app.world_mut().resource_mut::<EditorState>().map_unchanged(|state| &mut state.data)
        }

        fn open(&mut self) {
            open(self.app.world_mut(), PATH);
            assert_eq!(self.data().open.len(), 1);
        }

        /// The weight is set to each of `values` while it's dragged, then let go of.
        fn drag_weight(&mut self, values: &[f64]) {
            let one = &mut self.data().open[0];
            for value in values {
                let change = vec![("weight".to_owned(), Some(Value::Number((*value).into())))];
                one.change(&change, "Edit Weight".into()).unwrap();
            }
            one.end_edit();
        }

        fn text(&mut self) -> String {
            self.data().open[0].now.text().to_owned()
        }

        fn toasts(&self) -> Vec<String> {
            self.app.world().resource::<EditorState>().toasts.list().iter().map(|t| format!("{} {}", t.text, t.sub_text)).collect()
        }

        fn look(&mut self) {
            let root = self.root.clone();
            look_at_files(&mut self.app.world_mut().resource_mut::<EditorState>(), &root);
        }

        /// Draws the tab, `events` coming in; gives what's written in it and where.
        fn draw(&mut self, events: Vec<egui::Event>) -> Vec<(String, egui::Rect)> {
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(420.0, 900.0));
            let input = egui::RawInput { events, screen_rect: Some(screen), ..default() };
            let ctx = self.ctx.clone();
            let output = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| data_tab(ui, self.app.world_mut()));
            });
            written(&output)
        }

        fn click(&mut self, what: &str) {
            let drawn = self.draw(vec![]);
            let at = drawn.iter().rev().find(|(text, _)| text == what).unwrap_or_else(|| panic!("{what} in {drawn:?}")).1.center();
            self.draw(vec![egui::Event::PointerMoved(at)]);
            for pressed in [true, false] {
                self.draw(vec![egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: default() }]);
            }
        }

        /// The editor's window, with the top bar, the panels (but the viewport, which
        /// needs a picture) and the status bar drawn by their own systems ([`Self::whole`]).
        fn open_window(&mut self) {
            self.app.init_resource::<EditorLayout>().init_resource::<Thumbnails>().init_resource::<ActiveSequence>();
            self.app.init_resource::<crate::camera::EditorCameraPose>().init_resource::<SoundVolumes>().init_resource::<LevelFolders>();
            self.app.init_resource::<crate::preferences::Preferences>().init_resource::<crate::new_window::KeptWindow>();
            self.app.init_resource::<bevy_egui::EguiUserTextures>().init_resource::<crate::console_tab::ConsoleView>();
            let world = self.app.world_mut();
            world.resource_mut::<EditorLayout>().close(EditorTab::Viewport);
            let mut context = EguiContext::default();
            context.get_mut().set_fonts(theme::fonts());
            world.spawn((Window::default(), PrimaryWindow, context));
        }

        /// Draws the whole window, `events` coming in; gives what's written and where.
        fn whole(&mut self, events: Vec<egui::Event>) -> Vec<(String, egui::Rect)> {
            self.time += 0.02;
            let world = self.app.world_mut();
            let ctx = world.query::<&mut EguiContext>().single_mut(world).unwrap().get_mut().clone();
            ctx.begin_pass(egui::RawInput { events, time: Some(self.time), screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, SCREEN)), ..default() });
            world.run_system_cached(crate::ui::ui_menu_bar).unwrap();
            world.run_system_cached(crate::layout::ui_dock).unwrap();
            world.run_system_cached(menu::note_open_menus).unwrap();
            written(&ctx.end_pass())
        }

        fn press_at(&mut self, at: egui::Pos2) {
            self.whole(vec![egui::Event::PointerMoved(at)]);
            self.whole(vec![]);
            for pressed in [true, false] {
                self.whole(vec![egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: default() }]);
            }
        }

        /// A click on what's written in the window, as far as it's drawn.
        fn click_whole(&mut self, what: &str) {
            let at = self.find_whole(what);
            self.press_at(at);
        }

        fn find_whole(&mut self, what: &str) -> egui::Pos2 {
            self.whole(vec![]);
            let drawn = self.whole(vec![]);
            // Without its icons.
            let words = |text: &str| text.trim_matches(|c: char| !c.is_ascii() || c == ' ') == what;
            let at = drawn.iter().rev().find(|(text, _)| words(text));
            at.unwrap_or_else(|| panic!("{what} in {drawn:?}")).1.center()
        }

        /// A key pressed while editing.
        fn press_key(&mut self, key: KeyCode) {
            self.press_keys(&[key]);
        }

        /// The last of `keys` pressed, the others held.
        fn press_keys(&mut self, keys: &[KeyCode]) {
            let world = self.app.world_mut();
            keys.iter().for_each(|key| world.resource_mut::<ButtonInput<KeyCode>>().press(*key));
            world.run_system_cached(menu::menu_shortcuts).unwrap();
            keys.iter().for_each(|key| world.resource_mut::<ButtonInput<KeyCode>>().release(*key));
            world.resource_mut::<ButtonInput<KeyCode>>().clear();
        }

        fn game_reads(&mut self) -> (String, f32) {
            let item = self.app.world().resource::<DataAssets>().get::<Item>(PATH).unwrap();
            (item.name.clone(), item.weight)
        }
    }

    fn play(app: &mut App) {
        app.world_mut().resource_mut::<NextState<EngineMode>>().set(EngineMode::Playing);
        nos_engine::testing::run(app, 0.05);
    }

    fn written(output: &egui::FullOutput) -> Vec<(String, egui::Rect)> {
        let text = |shape: &egui::epaint::ClippedShape| match &shape.shape {
            egui::Shape::Text(t) => Some((t.galley.text().to_owned(), egui::Rect::from_min_size(t.pos, t.galley.size()))),
            _ => None,
        };
        output.shapes.iter().filter_map(text).collect()
    }

    fn says(drawn: &[(String, egui::Rect)], what: &str) -> bool {
        drawn.iter().any(|(text, _)| text.contains(what))
    }

    #[test]
    fn a_drag_is_one_step_and_a_save_writes_only_whats_edited() {
        let mut e = Editor::new("edit");
        e.open();
        assert!(!e.data().has_unsaved());
        e.drag_weight(&[2.0, 3.0, 4.25]);
        assert_eq!(e.data().now().undo.as_deref(), Some("Edit Weight"));
        assert_eq!(e.data().now().unsaved, ["Tape"]);
        let edited = TAPE.replace("Red,\n", "Red,\n        \"weight\": 4.25,\n");
        assert_eq!(e.text(), edited, "the comment and the bare word stay");
        undo_or_redo(e.app.world_mut(), false);
        assert_eq!((e.text(), e.data().has_unsaved()), (TAPE.to_owned(), false));
        assert!(e.data().now().undo.is_none());
        undo_or_redo(e.app.world_mut(), true);
        assert_eq!(e.text(), edited);
        assert_eq!(e.file(PATH), TAPE, "not saved yet");
        save_shown(e.app.world_mut());
        assert_eq!((e.file(PATH), e.data().has_unsaved()), (edited.clone(), false));
        assert!(e.toasts().iter().any(|t| t.contains("Saved Tape")), "{:?}", e.toasts());
        // Undone after the save: unsaved again. Back by hand to what's saved: not.
        undo_or_redo(e.app.world_mut(), false);
        assert!(e.data().has_unsaved());
        e.drag_weight(&[1.0, 4.25]);
        assert_eq!((e.text(), e.data().has_unsaved()), (edited, false));
        // Dragged and brought back is no step.
        let steps = e.data().open[0].undo.len();
        e.drag_weight(&[9.0, 4.25]);
        assert_eq!(e.data().open[0].undo.len(), steps);
    }

    #[test]
    fn its_rows_are_a_classs_and_edit_it() {
        let mut e = Editor::new("rows");
        assert!(says(&e.draw(vec![]), "No data file is open"));
        e.open();
        e.draw(vec![]);
        let drawn = e.draw(vec![]);
        for row in ["ITEM", "Name", "Weight", "Picture", "Goes With", "0 items", "NOT USED", "paint", "Red"] {
            assert!(drawn.iter().any(|(text, _)| text == row), "{row} in {drawn:?}");
        }
        // The level isn't changed by any of it.
        assert!(!e.app.world().resource::<EditorHistory>().unsaved());
        // Its right-click menu's Reset to Default, done by this panel though Properties
        // is drawn in the same frame.
        property_menu::open_menu_of(&e.ctx, "Name");
        e.draw(vec![]);
        let drawn = e.draw(vec![]);
        assert!(says(&drawn, "Reset to Default"));
        e.click("Reset to Default");
        let _ = e.ctx.clone().run(default(), |ctx| {
            property_menu::start_frame(ctx, || None);
            property_menu::end_frame(ctx);
        });
        e.draw(vec![]);
        assert_eq!(e.text(), TAPE.replace("        \"name\": \"Tape\",\n", ""), "only its own text goes");
        assert_eq!(e.data().now().undo.as_deref(), Some("Edit Name"));
        assert!(says(&e.draw(vec![]), "Tape*"), "marked unsaved");
        // The search finds a row by its name, or all by the kind's.
        e.data().search = "weig".into();
        let drawn = e.draw(vec![]);
        assert!(says(&drawn, "Weight") && !says(&drawn, "Picture"), "{drawn:?}");
        e.data().search = "item".into();
        let drawn = e.draw(vec![]);
        assert!(says(&drawn, "Weight") && says(&drawn, "Picture"));
    }

    #[test]
    fn a_kind_the_game_lost_keeps_all_it_says() {
        let mut e = Editor::new("gone kind");
        e.open();
        e.drag_weight(&[7.0]);
        let edited = e.text();
        // Hot Reload without it.
        let kind = e.app.world_mut().resource_mut::<DataRegistry>().0.remove("Item").unwrap();
        e.draw(vec![]);
        let drawn = e.draw(vec![]);
        assert!(says(&drawn, "no kind of data called Item") && says(&drawn, "NOT USED") && says(&drawn, "\"Tape\""), "{drawn:?}");
        save_shown(e.app.world_mut());
        assert_eq!(e.file(PATH), edited);
        // Back again: its rows too.
        e.app.world_mut().resource_mut::<DataRegistry>().0.insert("Item".into(), kind);
        e.draw(vec![]);
        assert!(says(&e.draw(vec![]), "Weight"));
        assert_eq!(e.text(), edited);
    }

    #[test]
    fn what_cant_be_read_isnt_opened_nor_written_over() {
        let mut e = Editor::new("unreadable");
        let broken = "(kind: \"Item\", fields: {\"name\": ";
        e.write(PATH, broken);
        open(e.app.world_mut(), PATH);
        assert!(e.data().open.is_empty() && e.toasts()[0].contains("Couldn't open Items/Tape.data.ron"), "{:?}", e.toasts());
        e.write(PATH, TAPE);
        e.open();
        e.drag_weight(&[2.0]);
        e.write(PATH, broken);
        save_shown(e.app.world_mut());
        assert_eq!(e.file(PATH), broken);
        assert!(e.data().has_unsaved() && says(&e.draw(vec![]), "can't be read now"));
        // Put right outside: the edit here still isn't lost.
        e.write(PATH, TAPE);
        save_shown(e.app.world_mut());
        assert!(e.file(PATH).contains("\"weight\": 2.0"));
    }

    #[test]
    fn a_file_changed_outside_is_shown_or_asked_about() {
        let mut e = Editor::new("outside");
        e.open();
        let theirs = TAPE.replace("\"Tape\"", "\"Old Tape\"");
        e.write(PATH, &theirs);
        e.look();
        assert_eq!((e.text(), e.data().has_unsaved()), (theirs.clone(), false));
        undo_or_redo(e.app.world_mut(), false);
        assert_eq!((e.text(), e.data().has_unsaved()), (TAPE.to_owned(), true), "a step, which Undo takes back");
        // With an unsaved edit: neither is lost.
        let again = TAPE.replace("\"Tape\"", "\"New Tape\"");
        for keep_mine in [true, false] {
            e.write(PATH, &again);
            e.look();
            save_shown(e.app.world_mut());
            assert_eq!((e.file(PATH), e.text()), (again.clone(), TAPE.to_owned()), "not written over");
            e.draw(vec![]);
            if keep_mine {
                e.click("Keep Mine");
                save_shown(e.app.world_mut());
                assert_eq!(e.file(PATH), TAPE);
                e.drag_weight(&[2.0]);
                undo_or_redo(e.app.world_mut(), false);
                e.write(PATH, &theirs);
                e.look();
                undo_or_redo(e.app.world_mut(), false);
            } else {
                e.click("Use the File's");
                assert_eq!((e.text(), e.data().has_unsaved()), (again.clone(), false));
            }
        }
        // Deleted outside: Save makes it again.
        std::fs::remove_file(e.root.join(PATH)).unwrap();
        e.look();
        assert!(says(&e.draw(vec![]), "Save makes it again") && e.data().now().can_save);
        save_shown(e.app.world_mut());
        assert_eq!(e.file(PATH), again);
    }

    #[test]
    fn moved_renamed_and_deleted_in_assets_the_open_one_follows() {
        let mut e = Editor::new("move");
        e.write("Items/Key.data.ron", "(kind: \"Item\", fields: {\"goes_with\": [\"Items/Tape.data.ron\"]})");
        e.open();
        open(e.app.world_mut(), "Items/Key.data.ron");
        e.drag_weight(&[2.0]);
        let root = e.root.clone();
        crate::content::move_in_editor(e.app.world_mut(), &root, "Items", "Things");
        e.look();
        let texts = e.data().unsaved_texts();
        assert_eq!(texts.keys().collect::<Vec<_>>(), ["Things/Tape.data.ron"], "the edit stays, the key needs no saving");
        assert!(e.data().open[1].now.text().contains("\"Things/Tape.data.ron\""));
        save_all(e.app.world_mut());
        assert!(e.file("Things/Tape.data.ron").contains("2.0") && !e.root.join(PATH).exists());
        // Undo after it doesn't bring back the old names.
        undo_or_redo(e.app.world_mut(), false);
        // What the one that's open names counts as it is now.
        let key = e.data().open[1].now.clone();
        e.data().open[1].now.set("goes_with", None).unwrap();
        assert_eq!(e.data().unsaved_texts().len(), 1);
        e.data().open[1].now = key;
        assert_eq!(retarget(e.app.world_mut(), "Things/Tape.data.ron", "Things/Old.data.ron"), 0);
        assert!(e.data().open[1].now.text().contains("Things/Old.data.ron"));
        close_deleted(e.app.world_mut(), "Things/Tape.data.ron");
        assert_eq!(e.data().now().shown.as_deref(), Some("Key"));
        close_deleted(e.app.world_mut(), "Things");
        assert_eq!(e.data().now(), DataNow::default());
    }

    #[test]
    fn what_an_unsaved_edit_names_counts_as_used() {
        let mut e = Editor::new("uses");
        e.write("Items/Key.data.ron", "(kind: \"Item\", fields: {})");
        e.open();
        let root = e.root.clone();
        let users = |e: &mut Editor| references::referencers(e.app.world_mut(), &root, "Items/Key.data.ron");
        assert_eq!(users(&mut e), []);
        let key = Value::Seq(vec![Value::String("Items/Key.data.ron".into())]);
        e.data().open[0].change(&vec![("goes_with".to_owned(), Some(key))], "Edit Goes With".into()).unwrap();
        assert_eq!(users(&mut e), [references::Referencer::File { path: PATH.into(), uses: 1 }], "the Delete window lists it");
        assert_eq!(retarget(e.app.world_mut(), "Items/Key.data.ron", "Items/New Key.data.ron"), 1);
        assert_eq!(users(&mut e), []);
    }

    #[test]
    fn a_game_sees_unsaved_edits_and_closing_without_saving_takes_them_back() {
        let mut e = Editor::new("play");
        e.open();
        e.drag_weight(&[2.0]);
        play(&mut e.app);
        assert_eq!(e.game_reads(), ("Tape".into(), 2.0), "from the start");
        // While it's dragged nothing yet; let go of, at once.
        let change = vec![("weight".to_owned(), Some(Value::Number(5.0.into())))];
        e.data().open[0].change(&change, "Edit Weight".into()).unwrap();
        e.app.update();
        assert_eq!(e.game_reads().1, 2.0);
        e.data().open[0].end_edit();
        e.app.update();
        assert_eq!(e.game_reads().1, 5.0);
        save_shown(e.app.world_mut());
        assert!(e.file(PATH).contains("5.0"));
        e.drag_weight(&[6.0]);
        e.app.update();
        assert_eq!(e.game_reads().1, 6.0);
        e.draw(vec![]);
        e.click(icons::X);
        assert!(says(&e.draw(vec![]), "Save the changes to Tape?"));
        e.click("Don't save");
        assert!(e.data().open.is_empty());
        assert_eq!(e.game_reads().1, 5.0, "the file's again");
        stop(&mut e.app);
        e.open();
        play(&mut e.app);
        assert_eq!(e.game_reads().1, 5.0);
        stop(&mut e.app);
        assert!(!e.data().has_unsaved());
    }

    #[test]
    fn closing_the_editor_asks_about_them_and_another_level_doesnt() {
        let mut e = Editor::new("exit");
        e.open();
        e.drag_weight(&[2.0]);
        let leave = |e: &mut Editor, to: Leave| {
            e.app.world_mut().resource_mut::<EditorState>().leaving = Some(Leaving::new(to));
            for _ in 0..5 {
                e.app.world_mut().run_system_once(leave_level).unwrap();
            }
            let waits = e.app.world_mut().resource_mut::<EditorState>().leaving.take().is_some();
            (waits, e.app.world().resource::<Events<AppExit>>().len())
        };
        assert_eq!(leave(&mut e, Leave::Open("Other.level.ron".into())), (false, 0), "they stay open");
        assert!(!e.data().has_keys(), "the other level has the keys");
        assert_eq!(leave(&mut e, Leave::Exit), (true, 0), "asked first");
        let root = e.root.clone();
        assert_eq!(e.data().save_all(&root), (vec!["Tape".to_owned()], vec![]));
        let mut leave_again = || {
            e.app.world_mut().resource_mut::<EditorState>().leaving = Some(Leaving::new(Leave::Exit));
            for _ in 0..5 {
                e.app.world_mut().run_system_once(leave_level).unwrap();
            }
            e.app.world().resource::<Events<AppExit>>().len()
        };
        assert_eq!(leave_again(), 1);
    }

    #[test]
    fn its_tab_has_the_keys_once_clicked() {
        let mut e = Editor::new("keys");
        e.open();
        e.drag_weight(&[2.0]);
        let now = |e: &Editor| {
            let world = e.app.world();
            MenuContext::new(is_playing(world), world.resource::<EditorState>(), world.resource::<EditorHistory>(), &default())
        };
        let pressed = |key| {
            let mut keys = ButtonInput::default();
            keys.press(KeyCode::ControlLeft);
            keys.press(key);
            keys
        };
        use MenuCommand as C;
        assert_eq!(menu::shortcut_command(&pressed(KeyCode::KeyS), &now(&e)), Some(C::SaveData));
        assert_eq!((C::SaveData.keys_now(&now(&e)), C::SaveLevel.keys_now(&now(&e))), ("Ctrl+S".into(), String::new()));
        assert_eq!(menu::shortcut_command(&pressed(KeyCode::KeyD), &now(&e)), None, "the level's selection waits");
        menu::run(e.app.world_mut(), C::Undo);
        assert_eq!(e.text(), TAPE);
        assert_eq!(menu::shortcut_command(&pressed(KeyCode::KeyS), &now(&e)), Some(C::SaveData), "nothing to save, but not the level");
        menu::run(e.app.world_mut(), C::Redo);
        // Playing, they work too; the level's don't.
        let playing = MenuContext { playing: true, ..now(&e) };
        assert!([C::SaveData, C::SaveAll, C::Undo].iter().all(|c| c.why_not(&playing).is_none()) && C::SaveLevel.why_not(&playing).is_some());
        // A click elsewhere gives them back.
        e.data().lose_keys();
        assert_eq!(menu::shortcut_command(&pressed(KeyCode::KeyS), &now(&e)), Some(C::SaveLevel));
        assert_eq!(now(&e).undo, None, "the level's");
        e.click("Weight");
        assert!(e.data().now().keys);
        menu::run(e.app.world_mut(), C::SaveAll);
        assert!(e.file(PATH).contains("2.0"));
    }

    /// Through the real systems: the game's keys while playing.
    #[test]
    fn its_keys_work_while_playing_and_the_game_sees_none() {
        let mut e = Editor::new("playing keys");
        let mut actions = e.app.world_mut().resource_mut::<InputActions>();
        for (action, key) in [("S", KeyCode::KeyS), ("Z", KeyCode::KeyZ), ("Y", KeyCode::KeyY)] {
            actions.bind_key("Game", action, key, Vec3::X);
        }
        actions.add_context("Game", 0, true);
        e.open();
        play(&mut e.app);
        // Ctrl and `key` pressed and let go; gives whether the game saw `action`.
        let press = |e: &mut Editor, action: &str, key: KeyCode| {
            let mut seen = false;
            for state in [ButtonState::Pressed, ButtonState::Released] {
                for key_code in [KeyCode::ControlLeft, key] {
                    let logical_key = bevy::input::keyboard::Key::Dead(None);
                    e.app.world_mut().send_event(KeyboardInput { key_code, logical_key, state, text: None, repeat: false, window: Entity::PLACEHOLDER });
                }
                e.app.update();
                let state = e.app.world().resource::<InputActions>().state(action);
                seen |= state.down || state.started;
            }
            seen
        };
        // Play took the keys: they're the game's.
        e.drag_weight(&[2.0]);
        assert!(press(&mut e, "S", KeyCode::KeyS) && e.file(PATH) == TAPE);
        // The mouse freed (Shift+F1, or a game that shows it) and the tab clicked, they're
        // its own.
        nos_engine::player::set_mouse_captured(e.app.world_mut(), false);
        e.click("Weight");
        assert!(!press(&mut e, "S", KeyCode::KeyS), "the game sees nothing");
        let saved = e.file(PATH);
        assert!(saved.contains("\"weight\": 2.0"), "{saved}");
        assert!(!press(&mut e, "Z", KeyCode::KeyZ));
        assert_eq!(e.text(), TAPE);
        assert!(!press(&mut e, "Y", KeyCode::KeyY));
        assert_eq!(e.text(), saved);
        assert!(!press(&mut e, "S", KeyCode::KeyS), "nor with nothing to save");
    }

    #[test]
    fn the_top_bars_menus_are_its_while_it_has_the_keys() {
        let mut e = Editor::new("top bar");
        e.open_window();
        e.open();
        for _ in 0..3 {
            e.whole(vec![]);
        }
        e.app.world_mut().resource_mut::<EditorHistory>().add_step("Move Lamp");
        e.drag_weight(&[2.0]);
        e.click_whole("Edit");
        let drawn = e.whole(vec![]);
        assert!(says(&drawn, "Undo Edit Weight"), "{drawn:?}");
        e.click_whole("Undo Edit Weight");
        assert_eq!(e.text(), TAPE);
        assert!(e.app.world().resource::<EditorHistory>().request.is_none(), "the level's undo isn't asked for");
        // File shows its keys, and the save is its.
        e.click_whole("Edit");
        e.click_whole("Redo Edit Weight");
        e.click_whole("File");
        let drawn = e.whole(vec![]);
        let line = drawn.iter().find(|(text, _)| text == "Save Data File").unwrap().1;
        let keys = drawn.iter().find(|(text, _)| text == "Ctrl+S").unwrap().1;
        assert!((line.center().y - keys.center().y).abs() < 4.0, "{drawn:?}");
        e.click_whole("Save Data File");
        assert!(e.file(PATH).contains("\"weight\": 2.0"));
        // The status bar leaves them, another panel takes them.
        e.click_whole("1 to save");
        assert!(e.data().has_keys());
        e.press_at(egui::pos2(60.0, 600.0));
        assert!(!e.data().has_keys(), "Scene's");
    }

    #[test]
    fn what_changes_the_level_from_the_top_bar_gives_the_level_the_keys() {
        let mut e = Editor::new("create");
        e.open_window();
        e.open();
        e.drag_weight(&[2.0]);
        let changed = e.text();
        e.click_whole("Create");
        let lights = e.find_whole("Lights");
        e.whole(vec![egui::Event::PointerMoved(lights)]); // it opens under the mouse
        assert!(e.data().has_keys(), "opening the menu changes nothing yet");
        e.click_whole("Point Light");
        assert!(!e.data().has_keys());
        let light = e.app.world().resource::<EditorState>().selected.main().expect("the light, selected");
        assert!(e.app.world().get::<LevelObject>(light).is_some());
        // As the history notes it (`history`).
        e.app.world_mut().resource_mut::<EditorHistory>().add_step("Add Point Light");
        for _ in 0..3 {
            e.whole(vec![]); // the menu closes
        }
        e.press_keys(&[KeyCode::ControlLeft, KeyCode::KeyZ]);
        let asked = |e: &mut Editor| e.app.world_mut().resource_mut::<EditorHistory>().request.take();
        assert!(matches!(asked(&mut e), Some(crate::history::HistoryRequest::Undo)), "the level's undo");
        assert_eq!(e.text(), changed, "not the weight's");
        e.press_keys(&[KeyCode::ControlLeft, KeyCode::KeyD]);
        let copy = e.app.world().resource::<EditorState>().selected.main().unwrap();
        assert_ne!(copy, light, "Ctrl+D is the light's");
        // The tab clicked again, Undo from the menu is its.
        e.click_whole("Weight");
        assert!(e.data().has_keys());
        e.click_whole("Edit");
        e.click_whole("Undo Edit Weight");
        assert!(asked(&mut e).is_none());
        assert_eq!(e.text(), TAPE);
        // So are Duplicate's from a menu the level's from then on.
        e.click_whole("Edit");
        e.click_whole("Duplicate");
        assert_ne!(e.app.world().resource::<EditorState>().selected.main(), Some(copy));
        assert!(!e.data().has_keys());
    }

    #[test]
    fn every_command_on_the_level_takes_the_keys_and_undo_and_saves_dont() {
        use MenuCommand as C;
        let mut e = Editor::new("commands");
        e.open();
        let level = |e: &mut Editor| {
            let data = LevelObjectData::new("Lamp", Transform::IDENTITY, ObjectKind::Empty);
            let lamp = spawn_object(e.app.world_mut(), &data);
            e.app.world_mut().resource_mut::<EditorState>().selected.set([lamp]);
        };
        for command in [C::Duplicate, C::Delete, C::Rename, C::HideSelected, C::ShowAll, C::DropToFloor, C::SelectAll, C::DeselectAll, C::InvertSelection] {
            level(&mut e);
            e.data().focused = true;
            menu::run(e.app.world_mut(), command);
            assert!(!e.data().has_keys(), "{command:?}");
        }
        e.data().focused = true;
        for command in [C::Undo, C::Redo, C::SaveData, C::SaveAll, C::SaveLevel, C::SaveLevelAs, C::Preferences] {
            menu::run(e.app.world_mut(), command);
            assert!(e.data().has_keys(), "{command:?}");
        }
        // Placed from Assets.
        let data = LevelObjectData::new("Sofa", Transform::IDENTITY, ObjectKind::Empty);
        crate::outliner::add_objects(e.app.world_mut(), vec![data], "Sofa");
        assert!(!e.data().has_keys());
    }

    #[test]
    fn opened_from_assets_it_has_the_keys_at_once() {
        let mut e = Editor::new("double click");
        e.open_window();
        let root = e.root.clone();
        let content = &mut e.app.world_mut().resource_mut::<EditorState>().into_inner().content;
        content.reveal(PATH);
        content.scan(&root);
        let lamp = spawn_object(e.app.world_mut(), &LevelObjectData::new("Lamp", Transform::IDENTITY, ObjectKind::Empty));
        e.app.world_mut().resource_mut::<EditorState>().selected.set([lamp]);
        e.app.world_mut().resource_mut::<EditorLayout>().show_content_browser();
        for _ in 0..12 {
            e.whole(vec![]);
        }
        // Pressed twice: Assets takes the keys, then the tab that isn't there yet.
        e.click_whole("Tape");
        assert!(!e.data().has_keys() && e.data().open.is_empty());
        e.click_whole("Tape");
        assert_eq!(e.data().now().shown.as_deref(), Some("Tape"));
        for _ in 0..3 {
            assert!(e.data().has_keys());
            e.whole(vec![]);
        }
        e.press_key(KeyCode::Delete);
        assert!(e.app.world().get_entity(lamp).is_ok(), "the level's object stays");
        // Its title is all in sight, though the three beside each other don't fit.
        e.drag_weight(&[2.0]);
        let drawn = e.whole(vec![]);
        let title = drawn.iter().find(|(text, _)| text.ends_with("Data File*")).unwrap_or_else(|| panic!("{drawn:?}")).1;
        assert!(title.right() < SCREEN.x - 8.0, "{title:?}");
        // A click in the Asset Tray takes the keys, though it floats.
        e.click_whole("Items");
        assert!(!e.data().has_keys());
        e.press_key(KeyCode::Delete);
        assert!(e.app.world().get_entity(lamp).is_ok(), "they're Assets' now");
    }

    #[test]
    fn rename_in_scene_waits_while_it_has_the_keys() {
        let mut e = Editor::new("rename");
        e.open_window();
        e.app.world_mut().resource_mut::<LevelFolders>().0.push("Attic".into());
        e.app.world_mut().resource_mut::<EditorState>().outliner.folder = Some("Attic".into());
        e.open();
        let f2 = || egui::Event::Key { key: egui::Key::F2, physical_key: None, pressed: true, repeat: false, modifiers: default() };
        let renames = |e: &mut Editor| {
            e.whole(vec![]);
            e.whole(vec![f2()]);
            e.app.world().resource::<EditorState>().outliner.is_renaming()
        };
        assert!(!renames(&mut e));
        e.press_at(egui::pos2(60.0, 600.0));
        e.app.world_mut().resource_mut::<EditorState>().outliner.folder = Some("Attic".into());
        assert!(renames(&mut e), "Scene clicked");
    }

    #[test]
    fn save_with_nothing_to_save_says_the_level_isnt() {
        let mut e = Editor::new("nothing to save");
        e.open();
        save_shown(e.app.world_mut());
        assert!(e.toasts().is_empty());
        // The level changed.
        e.app.world_mut().resource_mut::<EditorHistory>().add_step("Move Lamp");
        let now = MenuContext::new(false, e.app.world().resource(), e.app.world().resource(), &default());
        assert!(now.level_unsaved);
        menu::run(e.app.world_mut(), MenuCommand::SaveData);
        assert!(e.toasts()[0].contains("Tape has no unsaved changes") && e.toasts()[0].contains("The level has"), "{:?}", e.toasts());
        assert_eq!(e.file(PATH), TAPE);
    }

    /// One with a byte order mark isn't opened, as the game doesn't read it.
    #[test]
    fn a_file_with_a_byte_order_mark_is_left_alone() {
        let mut e = Editor::new("mark");
        let marked = format!("\u{feff}{TAPE}");
        e.write(PATH, &marked);
        open(e.app.world_mut(), PATH);
        assert!(e.data().open.is_empty() && e.toasts()[0].contains("Couldn't open"), "{:?}", e.toasts());
        assert_eq!(e.file(PATH), marked);
    }
}
