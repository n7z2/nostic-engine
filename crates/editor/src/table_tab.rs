//! Data tables opened in the editor: the **Data Table** tab, the open ones in a strip at
//! its top. (Unreal: the Data Table editor, its grid of rows and the Row Editor under it.)
//!
//! - Its rows in a grid: each row's number and name, then a column a field of the rows'
//!   kind of data, by the name Properties shows; each cell its value, the kind's default
//!   dimmed where the row gives none, one the kind can't read in the warning colour.
//!   **Search rows** finds rows by their name or a cell. A click chooses a row, a double
//!   click (or F2) renames it in its cell.
//! - **+ Row** adds one after the chosen row; the buttons over the grid move the chosen
//!   one up and down, rename, duplicate (Ctrl+D) and delete it (Delete). Names stay
//!   their own in any case, as game code finds rows (`Rat 2` for a second `Rat`).
//! - Under the grid the chosen row: its name, and its fields with the rows Properties
//!   has for each kind of field (`details::Panel::data`), searched by their own box. What
//!   the row says that its kind can't read is kept as it is, shown under Not Used.
//! - As in the Data File tab (`data_assets`, which keeps them as `OpenDataAssets::tables`):
//!   an unsaved change marks it `*` (its name, the tab's title, the status bar), Save
//!   (Save Level's keys while it has the keys, File > Save Data File) writes it, Undo and
//!   Redo are its own then, closing it or the editor asks. Play reads it as it is here,
//!   saved or not, and while playing the game reads each change once it's made
//!   (`read_table_again`, its rows kept where they are in memory).
//! - **Reimport** (here, or in Assets' menu) reads the CSV it was made from again
//!   (`DataTable::reimported`): its rows become the CSV's, as a step to undo, unsaved
//!   until saved, with what the CSV left out said under the bar. **Export as CSV...**
//!   writes its rows as a spreadsheet's CSV (`DataTable::to_csv`) where the person
//!   chooses. (Unreal: the Data Table editor's Reimport and Export as CSV.)
//! - Its file is looked at now and then: one changed outside is read again, or with
//!   unsaved changes here the person chooses; one that can't be read is never written
//!   over. It's written as `DataTable::to_text` writes a table: comments in a file
//!   written by hand aren't kept.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::{mpsc, Mutex},
    time::SystemTime,
};

use bevy::{ecs::world::CommandQueue, prelude::*};
use bevy_egui::egui;
use nos_engine::actor::{read_table_again, DataRegistry, DataTable, FieldList, TableRow};
use ron::Value;

use crate::{
    asset_picker::Library,
    content::{after_move, shown_name, ContentKind},
    data_assets::{self, DataNow},
    details::{self, is_playing, Files, Panel},
    details_view::DetailsViewOptions,
    layout::EditorTab,
    menu::MenuCommand,
    property_menu,
    references::{self, is_in, NotPaths},
    shortcuts::{self, Command as Key},
    theme::{self, icons},
    thumbs::Thumbnails,
    ui::EditorState,
};

/// How many undo steps each keeps.
const STEPS: usize = 200;

/// How often the shown one's file is looked at, in seconds.
const LOOK_EVERY: f64 = 1.0;

/// This panel's name for what's kept between frames (`property_menu`, `details_view`).
const PANEL: &str = "data table";

/// How tall a row of the grid is, and how wide its columns are: the row's number, its
/// name, a field's.
const ROW_HEIGHT: f32 = 22.0;
const NUMBER: f32 = 36.0;
const NAME: f32 = 160.0;
const CELL: f32 = 150.0;

/// How tall the chosen row's settings under the grid are at first.
const ROW_SETTINGS: f32 = 300.0;

/// What it was, to go back (or on) to, and what that undoes.
#[derive(Clone)]
struct Step {
    label: String,
    table: DataTable,
}

/// What became of an open one's file outside the editor, where that can't be taken over.
#[derive(Clone, Debug, PartialEq)]
enum Outside {
    /// It says something else now, and there are unsaved changes here.
    Changed(DataTable),
    /// It can't be read, and why.
    Unreadable(String),
}

/// A data table open in the tab.
struct OpenTable {
    /// Its file's path in `assets/`.
    path: String,
    now: DataTable,
    /// As its file was when it was last read or written.
    saved: DataTable,
    /// When its file was last changed, as last read or written, and when it was last
    /// looked at.
    stamp: Option<SystemTime>,
    looked: f64,
    /// Its file isn't there any more.
    gone: bool,
    outside: Option<Outside>,
    undo: Vec<Step>,
    redo: Vec<Step>,
    /// As it was before the change being made (dragged, typed, clicked), and what that
    /// change is called: an undo step once it's let go of ([`OpenTable::finish`]).
    held: Option<(DataTable, String)>,
    /// The row chosen, the one being renamed in its cell with its name so far, and a
    /// name being typed in the Row Name box: the name that row had as typing began and
    /// what's typed (it becomes the row's once typing ends, found by that name).
    row: Option<usize>,
    renaming: Option<(usize, String)>,
    naming: Option<(String, String)>,
    /// The grid scrolls to the chosen row next time it's drawn.
    reveal: bool,
    /// The table the game that's playing has read.
    played: DataTable,
    /// What the last Reimport left out of its CSV, said under the bar until hidden.
    reimported: Option<Vec<String>>,
}

/// A row's name as rows are found: in any case, without spaces around it.
fn row_key(name: &str) -> String {
    name.trim().to_lowercase()
}

/// A name no other row of `table` has (but the `except`th) in any case: `wanted`, else
/// with a number after it.
fn free_name(table: &DataTable, wanted: &str, except: Option<usize>) -> String {
    let taken = |name: &str| table.rows.iter().enumerate().any(|(nth, row)| Some(nth) != except && row_key(&row.name) == row_key(name));
    (1..).map(|nth| if nth == 1 { wanted.to_owned() } else { format!("{wanted} {nth}") }).find(|name| !taken(name)).unwrap_or_default()
}

/// When the file at `path` of `root` was last changed.
fn stamp_of(root: &Path, path: &str) -> Option<SystemTime> {
    std::fs::metadata(root.join(path)).and_then(|meta| meta.modified()).ok()
}

impl OpenTable {
    fn open(root: &Path, path: &str) -> Result<Self, String> {
        let table = DataTable::load(&root.join(path))?;
        Ok(Self {
            path: path.to_owned(),
            saved: table.clone(),
            row: (!table.rows.is_empty()).then_some(0),
            now: table,
            stamp: stamp_of(root, path),
            looked: f64::NEG_INFINITY,
            gone: false,
            outside: None,
            undo: Vec::new(),
            redo: Vec::new(),
            held: None,
            renaming: None,
            naming: None,
            reveal: false,
            played: DataTable::default(),
            reimported: None,
        })
    }

    /// Its name, as Assets shows it.
    fn name(&self) -> String {
        shown_name(&self.path, Some(ContentKind::DataTable))
    }

    fn unsaved(&self) -> bool {
        self.now != self.saved
    }

    fn can_save(&self) -> bool {
        self.unsaved() || self.gone
    }

    fn add_step(&mut self, label: String, before: DataTable) {
        self.undo.push(Step { label, table: before });
        if self.undo.len() > STEPS {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    /// It was `before` until now, the change called `label`; part of the change held, if
    /// one is.
    fn hold(&mut self, before: DataTable, label: &str) {
        if self.held.is_none() && before != self.now {
            self.held = Some((before, label.to_owned()));
        }
    }

    /// The change being made is over: an undo step, unless it came back to where it began.
    fn finish(&mut self) {
        let Some((before, label)) = self.held.take() else { return };
        if before != self.now {
            self.add_step(label, before);
        }
    }

    /// Goes a step back, or on again. Not while a change is being made.
    fn undo_or_redo(&mut self, redo: bool) {
        if self.held.is_some() {
            return;
        }
        let (from, to) = if redo { (&mut self.redo, &mut self.undo) } else { (&mut self.undo, &mut self.redo) };
        let Some(step) = from.pop() else { return };
        // A name being typed is given up: it was typed for what's undone.
        (self.renaming, self.naming) = (None, None);
        to.push(Step { label: step.label, table: std::mem::replace(&mut self.now, step.table) });
        self.keep_chosen();
    }

    /// Goes back to what's saved, as a step of its own.
    fn go_back_to_saved(&mut self) {
        self.finish();
        if self.unsaved() {
            let before = std::mem::replace(&mut self.now, self.saved.clone());
            self.add_step("Back to the Saved File".into(), before);
            self.keep_chosen();
        }
    }

    /// Shows what the file says now instead, as a step of its own.
    fn use_files(&mut self, file: DataTable) {
        (self.held, self.renaming, self.naming) = (None, None, None);
        let before = std::mem::replace(&mut self.now, file.clone());
        if before != self.now {
            self.add_step("Change of the File".into(), before);
        }
        (self.saved, self.outside) = (file, None);
        self.keep_chosen();
    }

    /// Now and then (`time`, in seconds), [`look_now`](Self::look_now).
    fn look(&mut self, root: &Path, time: f64) -> bool {
        if time - self.looked < LOOK_EVERY || self.held.is_some() {
            return false;
        }
        self.looked = time;
        self.look_now(root)
    }

    /// Looks whether its file was changed or deleted outside the editor. Gives true if it
    /// shows what the file says now.
    fn look_now(&mut self, root: &Path) -> bool {
        let stamp = match std::fs::metadata(root.join(&self.path)).and_then(|meta| meta.modified()) {
            Ok(stamp) => stamp,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                (self.gone, self.outside, self.stamp) = (true, None, None);
                return false;
            }
            Err(e) => {
                self.outside = Some(Outside::Unreadable(e.to_string()));
                return false;
            }
        };
        self.gone = false;
        if self.stamp == Some(stamp) {
            return false;
        }
        self.stamp = Some(stamp);
        match DataTable::load(&root.join(&self.path)) {
            Err(why) => self.outside = Some(Outside::Unreadable(why)),
            Ok(file) if file == self.saved => self.outside = None,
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
        self.commit_naming();
        self.finish();
        self.look_now(root);
        match &self.outside {
            Some(Outside::Unreadable(why)) => return Err(format!("{} isn't written over, as it can't be read now: {why}", self.path)),
            Some(Outside::Changed(_)) => return Err(format!("{} was changed outside the editor: choose which to keep in the Data Table tab", self.path)),
            None => {}
        }
        self.now.save(&root.join(&self.path)).map_err(|why| format!("Couldn't save {}: {why}", self.path))?;
        (self.saved, self.gone, self.stamp) = (self.now.clone(), false, stamp_of(root, &self.path));
        Ok(())
    }

    /// `correct` done to its text, the saved one and every step's.
    fn correct(&mut self, correct: impl Fn(&str) -> String) {
        let steps = self.undo.iter_mut().chain(&mut self.redo).map(|step| &mut step.table);
        let held = self.held.iter_mut().map(|(table, _)| table);
        for table in steps.chain(held).chain([&mut self.now, &mut self.saved]) {
            let Ok(text) = table.to_text() else { continue };
            let new = correct(&text);
            if new != text {
                if let Ok(new) = DataTable::from_text(&new) {
                    *table = new;
                }
            }
        }
    }

    /// The row chosen is one it has (the last, if it has fewer now).
    fn keep_chosen(&mut self) {
        let count = self.now.rows.len();
        self.row = match self.row {
            _ if count == 0 => None,
            Some(nth) => Some(nth.min(count - 1)),
            None => None,
        };
        if self.renaming.as_ref().is_some_and(|(nth, _)| *nth >= count) {
            self.renaming = None;
        }
    }

    /// Chooses the `nth` row, the grid showing it; a name typed for the one chosen before
    /// is its name first.
    fn choose(&mut self, nth: usize) {
        self.commit_naming();
        (self.row, self.reveal) = (Some(nth), true);
    }

    /// What was being done before a change to the rows is its own step first: a name
    /// typed in the Row Name box, a field still being changed.
    fn settle(&mut self) {
        self.commit_naming();
        self.finish();
    }

    /// A row after the chosen one (or the last), of the kind's defaults, chosen.
    fn add_row(&mut self) {
        self.settle();
        let before = self.now.clone();
        let at = self.row.map_or(self.now.rows.len(), |nth| (nth + 1).min(self.now.rows.len()));
        let name = free_name(&self.now, "New Row", None);
        self.now.rows.insert(at, TableRow { name, ..default() });
        self.choose(at);
        self.hold(before, "Add Row");
    }

    /// A copy of the `nth` row after it, chosen, called as it is with a number.
    fn duplicate(&mut self, nth: usize) {
        self.settle();
        let Some(mut copy) = self.now.rows.get(nth).cloned() else { return };
        let before = self.now.clone();
        copy.name = free_name(&self.now, copy.name.trim(), None);
        self.now.rows.insert(nth + 1, copy);
        self.choose(nth + 1);
        self.hold(before, "Duplicate Row");
    }

    fn delete(&mut self, nth: usize) {
        self.settle();
        if nth >= self.now.rows.len() {
            return;
        }
        let before = self.now.clone();
        self.now.rows.remove(nth);
        (self.renaming, self.naming) = (None, None);
        self.keep_chosen();
        self.hold(before, "Delete Row");
    }

    /// The `nth` row a place up or down, still chosen.
    fn move_row(&mut self, nth: usize, up: bool) {
        self.settle();
        let to = if up { nth.checked_sub(1) } else { Some(nth + 1).filter(|to| *to < self.now.rows.len()) };
        let Some(to) = to.filter(|_| nth < self.now.rows.len()) else { return };
        let before = self.now.clone();
        self.now.rows.swap(nth, to);
        self.renaming = None;
        self.choose(to);
        self.hold(before, "Move Row");
    }

    /// Renames the `nth` row `wanted` (trimmed), or with a number after it if another has
    /// that name in any case. Nothing for an empty name or its own. A step of its own,
    /// never part of another change.
    fn rename(&mut self, nth: usize, wanted: &str) {
        let wanted = wanted.trim();
        let Some(old) = self.now.rows.get(nth).map(|row| row.name.clone()) else { return };
        if wanted.is_empty() || wanted == old || wanted.chars().any(char::is_control) {
            return;
        }
        self.finish();
        let before = self.now.clone();
        self.now.rows[nth].name = free_name(&self.now, wanted, Some(nth));
        self.hold(before, "Rename Row");
        self.finish();
    }

    /// The name typed in the Row Name box ([`naming`](Self::naming)) becomes its row's;
    /// nothing if that row has gone or been renamed meanwhile.
    fn commit_naming(&mut self) {
        let Some((was, typed)) = self.naming.take() else { return };
        if let Some(nth) = self.now.rows.iter().position(|row| row.name == was) {
            self.rename(nth, &typed);
        }
    }

    /// Its rows become those of `table`, made from its CSV again, as a step of its own;
    /// `left_out` is said under the bar.
    fn reimport(&mut self, table: DataTable, left_out: Vec<String>) {
        self.settle();
        (self.renaming, self.naming) = (None, None);
        let before = self.now.clone();
        self.now.rows = table.rows;
        self.hold(before, "Reimport");
        self.finish();
        self.keep_chosen();
        if self.row.is_none() && !self.now.rows.is_empty() {
            self.row = Some(0);
        }
        self.reimported = Some(left_out);
    }

    /// The `nth` row's fields given `changes` (none: the default), the change `label`.
    fn edit(&mut self, nth: usize, changes: &[(String, Option<Value>)], label: &str) {
        let before = self.now.clone();
        let Some(row) = self.now.rows.get_mut(nth) else { return };
        for (name, value) in changes {
            match value {
                Some(value) => row.fields.insert(name.clone(), value.clone()),
                None => row.fields.remove(name),
            };
        }
        self.hold(before, label);
    }
}

/// The data tables open in the editor.
#[derive(Default)]
pub struct OpenTables {
    open: Vec<OpenTable>,
    /// The one shown, of `open`.
    shown: usize,
    /// What's typed in Search rows, and in the chosen row's settings' search box.
    search: String,
    settings_search: String,
    /// The tab was clicked last: Save, Undo, Redo, Delete, Ctrl+D and F2 are its own.
    focused: bool,
    /// Closing this one asks about its changes.
    closing: Option<String>,
    /// The computer's window for choosing where to export this one as CSV is open.
    exporting: Option<(String, Mutex<mpsc::Receiver<Option<PathBuf>>>)>,
}

impl OpenTables {
    fn shown(&self) -> Option<&OpenTable> {
        self.open.get(self.shown)
    }

    fn find(&mut self, path: &str) -> Option<&mut OpenTable> {
        self.open.iter_mut().find(|one| one.path == path)
    }

    /// Whether the keys are the shown one's.
    pub fn has_keys(&self) -> bool {
        self.focused && self.shown().is_some()
    }

    /// The row chosen, while the tab has the keys: Delete, Duplicate and Rename are for it.
    pub fn row_with_keys(&self) -> Option<usize> {
        self.shown().filter(|_| self.focused).and_then(|one| one.row.filter(|nth| *nth < one.now.rows.len()))
    }

    /// Something else was clicked.
    pub fn lose_keys(&mut self) {
        self.focused = false;
    }

    /// The tab isn't drawn: its question goes, and what's being changed is done.
    pub fn not_drawn(&mut self) {
        (self.focused, self.closing) = (false, None);
        self.finish_all();
    }

    /// Play starts: the game reads them as they are now.
    pub fn hand_over(&mut self) {
        self.finish_all();
        for one in &mut self.open {
            one.played = one.now.clone();
        }
    }

    /// What's being changed is done, and a name being typed is its row's.
    pub fn finish_all(&mut self) {
        for one in &mut self.open {
            one.renaming = None;
            one.commit_naming();
            one.finish();
        }
    }

    /// What the menus and the status bar need to know of them (`OpenDataAssets::now`).
    pub fn now(&self) -> DataNow {
        let shown = self.shown();
        DataNow {
            keys: self.has_keys(),
            shown: shown.map(OpenTable::name),
            can_save: shown.is_some_and(OpenTable::can_save),
            undo: shown.and_then(|one| Some(one.undo.last()?.label.clone())),
            redo: shown.and_then(|one| Some(one.redo.last()?.label.clone())),
            unsaved: self.open.iter().filter(|one| one.unsaved()).map(OpenTable::name).collect(),
        }
    }

    pub fn has_unsaved(&self) -> bool {
        self.open.iter().any(OpenTable::unsaved)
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
        self.open.iter_mut().for_each(OpenTable::go_back_to_saved);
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

fn tables(world: &mut World) -> &mut OpenTables {
    &mut world.resource_mut::<EditorState>().into_inner().data.tables
}

/// Where the files are: where the game reads them from.
fn root(world: &World) -> std::path::PathBuf {
    data_assets::root(world.get_resource())
}

/// Opens the data table at `path` in `assets/` in the tab, or shows it if it's open; says
/// why if it can't be read.
pub fn open(world: &mut World, path: &str) {
    let root = root(world);
    let state = &mut *world.resource_mut::<EditorState>();
    if state.data.tables.find(path).is_none() {
        match OpenTable::open(&root, path) {
            Ok(one) => state.data.tables.open.push(one),
            Err(why) => {
                state.toasts.push(crate::toast::ToastKind::Fail, format!("Couldn't open {path}"), why);
                return;
            }
        }
    }
    state.data.tables.shown = state.data.tables.open.iter().position(|one| one.path == path).unwrap_or(0);
    // Shown, it has the keys.
    state.level_has_keys();
    state.content.lose_keys();
    state.data.tables.focused = true;
    state.open_tab = Some(EditorTab::DataTable);
}

/// Save Data File while the tab has the keys: the one shown.
pub fn save_shown(world: &mut World) {
    let Some(path) = tables(world).shown().filter(|one| one.can_save()).map(|one| one.path.clone()) else { return };
    save(world, &path);
}

/// Saves the one at `path`; gives whether it could.
fn save(world: &mut World, path: &str) -> bool {
    let root = root(world);
    let state = &mut *world.resource_mut::<EditorState>();
    let Some(one) = state.data.tables.find(path) else { return false };
    let was_gone = one.gone;
    let result = one.save(&root).map(|()| format!("Saved {}", one.name()));
    // Also for the rows the fields choosing one of them offer.
    if was_gone || result.is_ok() {
        state.content.look_again();
    }
    let saved = result.is_ok();
    state.toasts.result(result);
    saved
}

/// Save All's part here: those with unsaved changes.
pub fn save_all(world: &mut World) {
    for path in tables(world).unsaved_paths() {
        save(world, &path);
    }
}

/// While playing: what changed here, once it's let go of, is read by the game at once.
pub fn show_to_game(world: &mut World) {
    let changed: Vec<(String, String)> = {
        let Some(state) = world.get_resource::<EditorState>() else { return };
        let changed = state.data.tables.open.iter().filter(|one| one.held.is_none() && one.played != one.now);
        changed.filter_map(|one| Some((one.path.clone(), one.now.to_text().ok()?))).collect()
    };
    for (path, text) in changed {
        tell_game(world, &path, &text);
    }
}

/// Has the game that's playing read `text` for the table at `path`.
fn tell_game(world: &mut World, path: &str, text: &str) {
    read_table_again(world, path, text);
    if let (Some(one), Ok(table)) = (tables(world).find(path), DataTable::from_text(text)) {
        one.played = table;
    }
}

/// The CSV the table at `path` (`table`) was made from, and how it's called here: the one
/// it names in `root` (the game's `assets/`), else the one outside the editor keeps in
/// `.editor/` (`import::ImportedFrom`); none if it wasn't made from one.
fn csv_of(world: &World, root: &Path, path: &str, table: &DataTable) -> Option<(PathBuf, String)> {
    if let Some(file) = table.source_file(root) {
        return Some((file, table.source.trim().to_owned()));
    }
    let from = world.get_resource::<crate::import::ImportedFrom>()?.of(path)?;
    Some((from.to_path_buf(), from.display().to_string()))
}

/// Reimport: the table at `path` is opened (or shown) here and its rows become what its
/// CSV says now, a step to undo, saved with Save; what the CSV left out is said under the
/// bar. Says why not, if it wasn't made from a CSV or that can't be read.
pub fn reimport(world: &mut World, path: &str) {
    open(world, path);
    let root = root(world);
    let Some(table) = tables(world).find(path).map(|one| one.now.clone()) else { return };
    let kind = world.get_resource::<DataRegistry>().and_then(|registry| registry.0.get(&table.kind));
    let csv = csv_of(world, &root, path, &table);
    let made = match (kind, &csv) {
        (None, _) => Err(format!("The game has no kind of data called {}: was it renamed, or its code not built?", table.kind)),
        (_, None) => Err("It wasn't made from a CSV: nothing to reimport".to_owned()),
        (Some(kind), Some((file, _))) => table.reimported_from(file, kind),
    };
    let shown = csv.map(|(_, shown)| shown).unwrap_or_default();
    let state = &mut *world.resource_mut::<EditorState>();
    let name = shown_name(path, Some(ContentKind::DataTable));
    match made {
        Err(why) => drop(state.toasts.push(crate::toast::ToastKind::Fail, format!("Couldn't reimport {name}"), why)),
        Ok((new, left_out)) => {
            let Some(one) = state.data.tables.find(path) else { return };
            let same = new.rows == one.now.rows;
            one.reimport(new, left_out);
            let text = if same { format!("{shown} says what {name} has already") } else { format!("Reimported {name} from {shown}: save it to keep it") };
            state.toasts.info(text);
        }
    }
}

/// Export as CSV...: the computer's own window asks where to write the table at `path`
/// as a spreadsheet's CSV. Never in a test or a run nobody is at ([`export_to`] there).
fn choose_export(world: &mut World, path: &str) {
    if tables(world).exporting.is_some() {
        world.resource_mut::<EditorState>().toasts.info("The window for choosing where to export is open already");
        return;
    }
    if cfg!(test) || nos_engine::settings::is_unattended() {
        return;
    }
    #[cfg(windows)]
    {
        use bevy::window::{PrimaryWindow, RawHandleWrapper};
        let editor = world.query_filtered::<&RawHandleWrapper, With<PrimaryWindow>>().single(world).ok().cloned();
        let root = root(world);
        let Some(one) = tables(world).find(path).map(|one| (one.now.clone(), one.name())) else { return };
        let (table, name) = one;
        // Beside the CSV it was made from, else in its folder of Assets.
        let source = csv_of(world, &root, path, &table).map(|(file, _)| file);
        let folder = source.as_ref().and_then(|file| file.parent().map(Path::to_path_buf)).unwrap_or_else(|| root.join(crate::content::parent(path)));
        let file = format!("{name}.csv");
        let (send, chosen) = mpsc::channel();
        // On a thread of its own, so the editor goes on behind it.
        std::thread::spawn(move || {
            let mut window = rfd::FileDialog::new().set_title("Export as CSV").add_filter("CSV", &["csv"]).set_file_name(file).set_directory(folder);
            if let Some(editor) = &editor {
                // SAFETY: on Windows a window can belong to one of another thread, and
                // `editor` keeps that one until this is closed.
                window = window.set_parent(&unsafe { editor.get_handle() });
            }
            let _ = send.send(window.save_file());
        });
        tables(world).exporting = Some((path.to_owned(), Mutex::new(chosen)));
    }
    #[cfg(not(windows))]
    world.resource_mut::<EditorState>().toasts.info("Export as CSV chooses its file in Windows' own window");
}

/// Writes the table at `path`, as it is here, to `file` as a spreadsheet's CSV; says
/// whether it could. Gives whether it did.
pub fn export_to(world: &mut World, path: &str, file: &Path) -> bool {
    let Some(table) = tables(world).find(path).map(|one| one.now.clone()) else { return false };
    let written = match world.get_resource::<DataRegistry>().and_then(|registry| registry.0.get(&table.kind)) {
        None => Err(format!("The game has no kind of data called {}, so its columns aren't known", table.kind)),
        Some(kind) => nos_engine::level::write_safely(file, &table.to_csv(&kind.fields)),
    };
    let name = shown_name(path, Some(ContentKind::DataTable));
    let done = written.is_ok();
    world.resource_mut::<EditorState>().toasts.result(written.map(|()| format!("Exported {name} as {}", file.display())).map_err(|why| format!("Couldn't export {name}: {why}")));
    done
}

/// The file chosen in the window [`choose_export`] opened is written.
pub fn take_chosen_export(world: &mut World) {
    let Some(state) = world.get_resource::<EditorState>() else { return };
    let Some((_, chosen)) = &state.data.tables.exporting else { return };
    let file = match chosen.lock().map(|chosen| chosen.try_recv()) {
        Ok(Err(mpsc::TryRecvError::Empty)) => return,
        Ok(Ok(file)) => file,
        _ => None,
    };
    let Some((path, _)) = tables(world).exporting.take() else { return };
    if let Some(file) = file {
        export_to(world, &path, &file);
    }
}

/// Undo or Redo of the one shown, while the tab has the keys.
pub fn undo_or_redo(world: &mut World, redo: bool) {
    let open = tables(world);
    let shown = open.shown;
    if let Some(one) = open.open.get_mut(shown).filter(|_| open.focused) {
        one.undo_or_redo(redo);
    }
}

/// Delete, Duplicate and Rename (Delete, Ctrl+D, F2) of the chosen row, while the tab
/// has the keys, as the Scene's do to objects.
pub fn act_on_row(world: &mut World, command: MenuCommand) {
    let open = tables(world);
    let Some(nth) = open.row_with_keys() else { return };
    let one = &mut open.open[open.shown];
    match command {
        MenuCommand::Delete => one.delete(nth),
        MenuCommand::Duplicate => one.duplicate(nth),
        MenuCommand::Rename => one.renaming = Some((nth, one.now.rows[nth].name.clone())),
        _ => {}
    }
    one.finish();
}

/// After a file or folder of `assets/` was moved or renamed here: the open ones follow
/// it, and what their rows name.
pub fn follow_move(world: &mut World, from: &str, to: &str) {
    retarget(world, from, to);
    let root = root(world);
    for one in &mut tables(world).open {
        if let Some(path) = after_move(&one.path, from, to) {
            one.path = path;
            one.stamp = stamp_of(&root, &one.path);
        }
    }
}

/// The open ones name `to` where they named `from`, as their files do now.
pub fn retarget(world: &mut World, from: &str, to: &str) {
    let not = NotPaths::of(world);
    for one in &mut tables(world).open {
        let path = one.path.clone();
        one.correct(|text| references::retarget(&path, text, from, to, &not));
    }
}

/// Closes those that were deleted: `path`, or in the folder `path`.
pub fn close_deleted(world: &mut World, path: &str) {
    let open = tables(world);
    for gone in open.open.iter().map(|one| one.path.clone()).filter(|one| is_in(one, path)).collect::<Vec<_>>() {
        open.close(&gone);
    }
}

/// For screenshots: the row chosen, by its name in any case (`--table-choose "Rat"`),
/// and what's typed in Search rows (`--table-search "lift"`).
pub fn set_up(world: &mut World, choose: Option<&str>, search: Option<&str>) {
    let open = tables(world);
    if let Some(search) = search {
        open.search = search.to_owned();
    }
    let shown = open.shown;
    let Some(one) = open.open.get_mut(shown) else { return };
    if let Some(nth) = choose.and_then(|name| one.now.rows.iter().position(|row| row_key(&row.name) == row_key(name))) {
        one.choose(nth);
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
    Reimport,
    Export,
    HideReimported,
}

/// The Data Table tab.
pub fn table_tab(ui: &mut egui::Ui, world: &mut World) {
    let root = root(world);
    tab_in(ui, world, &root);
}

pub(crate) fn tab_in(ui: &mut egui::Ui, world: &mut World, root: &Path) {
    property_menu::start_frame_of(ui.ctx(), PANEL, || world.get_resource_mut::<bevy_egui::EguiClipboard>()?.get_text());
    let mut open = std::mem::take(tables(world));
    data_assets::take_focus(ui, &mut open.focused);
    let (mut act, mut queue, mut said) = (None, CommandQueue::default(), Vec::new());
    if open.open.is_empty() {
        ui.add_space(24.0);
        ui.vertical_centered(|ui| ui.weak("No data table is open.\nDouble-click one in Assets."));
    } else {
        open.shown = open.shown.min(open.open.len() - 1);
        act = strip(ui, &open);
        let OpenTables { open: all, shown, search, settings_search, .. } = &mut open;
        let one = &mut all[*shown];
        if one.look(root, ui.input(|i| i.time)) {
            said.push(format!("{} was changed outside the editor, and is shown as it is now", one.path));
        }
        let known = kind_of(world, &one.now.kind).is_some();
        let csv = csv_of(world, root, &one.path, &one.now).map(|(_, shown)| shown).unwrap_or_default();
        act = bar(ui, one, is_playing(world), known, &csv).or(act);
        act = notices(ui, one, known, &csv).or(act);
        said.extend(body(ui, one, (search, settings_search), world, &mut queue));
        // Once it's let go of.
        let busy = crate::import_settings::is_dragging_in(ui) || crate::import_settings::is_typing_in(ui) || ui.input(|i| i.pointer.any_down());
        if !busy {
            one.finish();
        }
    }
    *tables(world) = open;
    queue.apply(world);
    for text in said {
        world.resource_mut::<EditorState>().toasts.info(text);
    }
    if let Some(act) = act {
        run(world, act);
    }
    ask_to_save(ui.ctx(), world);
    if let Some(failed) = property_menu::end_frame(ui.ctx()) {
        world.resource_mut::<EditorState>().toasts.fail(failed);
    }
}

fn kind_of<'w>(world: &'w World, kind: &str) -> Option<&'w FieldList> {
    Some(&world.get_resource::<DataRegistry>()?.0.get(kind)?.fields)
}

/// The open ones, the shown one lit; unsaved ones have a `*`.
fn strip(ui: &mut egui::Ui, open: &OpenTables) -> Option<Act> {
    let mut act = None;
    ui.horizontal_wrapped(|ui| {
        for (at, one) in open.open.iter().enumerate() {
            let star = if one.unsaved() { "*" } else { "" };
            let name = format!("{}  {}{star}", ContentKind::DataTable.icon(), one.name());
            let chip = theme::toggle(ui, at == open.shown, name, &format!("{} · {}", one.now.kind, one.path));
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

/// The shown one's buttons, and what it is; `source`: the CSV it's made from, if it is.
fn bar(ui: &mut egui::Ui, one: &OpenTable, playing: bool, known: bool, source: &str) -> Option<Act> {
    let mut act = None;
    let mut button = |ui: &mut egui::Ui, enabled: bool, icon: &str, hint: &str, why_not: &str, then: Act| {
        let shown = ui.add_enabled_ui(enabled, |ui| theme::icon_button(ui, icon, hint).on_disabled_hover_text(format!("{hint}\n{why_not}"))).inner;
        if shown.clicked() {
            act = Some(then);
        }
    };
    let keys = shortcuts::with_keys(ui.ctx(), "Save", Key::Menu(MenuCommand::SaveLevel));
    let nothing = "Nothing unsaved";
    theme::panel_bar(ui, |ui| {
        button(ui, true, icons::X, "Close", "", Act::Close(one.path.clone()));
        button(ui, !one.gone, icons::MAGNIFYING_GLASS, "Show in Assets", "Its file isn't there any more", Act::Reveal);
        button(ui, one.unsaved(), icons::CLOCK_COUNTER_CLOCKWISE, "Back to the saved file", nothing, Act::GoBack);
        button(ui, one.can_save(), icons::FLOPPY_DISK, &keys, nothing, Act::Save);
        let unknown = format!("The game has no kind of data called {}", one.now.kind);
        let export = if known { "" } else { unknown.as_str() };
        button(ui, known, icons::FILE_CSV, "Export as CSV...", export, Act::Export);
        let reimport = if source.is_empty() { "Reimport".to_owned() } else { format!("Reimport from {source}") };
        let why_not = if source.is_empty() { "It wasn't made from a CSV: Import one in Assets to make a table of it" } else { unknown.as_str() };
        button(ui, known && !source.is_empty(), icons::DOWNLOAD_SIMPLE, &reimport, why_not, Act::Reimport);
        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
            let count = one.now.rows.len();
            let about = match playing {
                true => "The game sees changes here as they're made; they stay after Stop.".to_owned(),
                false => format!("{}  ·  {count} row{}  ·  {}", one.now.kind, if count == 1 { "" } else { "s" }, one.path),
            };
            ui.add(egui::Label::new(egui::RichText::new(about).size(11.5).color(theme::TEXT_DIM)).truncate());
        });
    });
    act
}

/// What's wrong with the shown one's file or kind, and what a Reimport from the CSV
/// `source` left out.
fn notices(ui: &mut egui::Ui, one: &OpenTable, known: bool, source: &str) -> Option<Act> {
    let mut act = None;
    let mut warn = |text: String| drop(ui.add(egui::Label::new(egui::RichText::new(format!("{}  {text}", icons::WARNING)).color(theme::WARNING)).wrap()));
    if !known {
        warn(format!("The game has no kind of data called {}. Was it renamed, or its code not built? Its rows are shown as the file writes them, and kept.", one.now.kind));
    }
    match &one.outside {
        Some(Outside::Unreadable(why)) => warn(format!("Its file can't be read now, so it won't be written over: {why}")),
        Some(Outside::Changed(_)) => {
            warn("Its file was changed outside the editor, and there are unsaved changes here.".into());
            ui.horizontal(|ui| {
                if ui.button("Use the File's").on_hover_text("Undo brings back what's here").clicked() {
                    act = Some(Act::UseFiles);
                }
                if ui.button("Keep Mine").on_hover_text("Saving then writes over the file").clicked() {
                    act = Some(Act::KeepMine);
                }
            });
        }
        None if one.gone => warn("Its file isn't there any more. Save makes it again.".into()),
        None => {}
    }
    if let Some(left_out) = &one.reimported {
        ui.horizontal(|ui| {
            let (icon, colour, text) = match left_out.len() {
                0 => (icons::INFO, theme::TEXT_DIM, format!("Reimported from {source}: everything in it is read.")),
                n => (icons::WARNING, theme::WARNING, format!("Reimported from {source}: {n} thing{} left out.", if n == 1 { "" } else { "s" })),
            };
            ui.label(egui::RichText::new(format!("{icon}  {text}")).color(colour));
            if small(ui, icons::X, "Hide", true) {
                act = Some(Act::HideReimported);
            }
        });
        if !left_out.is_empty() {
            egui::ScrollArea::vertical().id_salt(("left out", one.path.as_str())).max_height(90.0).show(ui, |ui| {
                for line in left_out {
                    ui.add(egui::Label::new(egui::RichText::new(line).color(theme::WARNING)).wrap());
                }
            });
        }
    }
    act
}

/// The grid of rows, and the chosen row's settings under it. Gives what's to be said.
fn body(ui: &mut egui::Ui, one: &mut OpenTable, (search, settings_search): (&mut String, &mut String), world: &mut World, queue: &mut CommandQueue) -> Vec<String> {
    let mut options = world.get_resource_or_init::<DetailsViewOptions>().clone();
    let content = &mut world.resource_mut::<EditorState>().into_inner().content;
    let mut files = Files::assets(content);
    let in_browser = content.selected().map(str::to_owned);
    // Thumbnails are drawn while the world is only read.
    let mut thumbs = world.remove_resource::<Thumbnails>();
    let pictures = thumbs.as_mut().zip(world.get_resource::<Assets<Image>>());
    files.library = Library::new(in_browser, pictures);
    let list = kind_of(world, &one.now.kind);
    let mut commands = Commands::new(queue, world);
    // The grid keeps room for a few rows however short the tab (a notice over it too).
    let room = ui.available_height();
    let under = egui::TopBottomPanel::bottom(egui::Id::new(("table_row", one.path.as_str()))).resizable(true).default_height(ROW_SETTINGS.min(room * 0.5)).height_range(120.0..=(room - 150.0).clamp(120.0, 900.0));
    let frame = egui::Frame::NONE.inner_margin(egui::Margin { top: 6, ..egui::Margin::ZERO });
    let (typing, problem) = under.frame(frame).show_inside(ui, |ui| row_settings(ui, one, settings_search, list, (&files, &mut options), &mut commands)).inner;
    egui::CentralPanel::default().frame(egui::Frame::NONE).show_inside(ui, |ui| grid(ui, one, search, list));
    // Typing in the Row Name box has ended (Enter, a click elsewhere).
    if !typing {
        one.commit_naming();
    }
    drop(files);
    if let Some(thumbs) = thumbs {
        world.insert_resource(thumbs);
    }
    world.get_resource_or_init::<DetailsViewOptions>().set_if_neq(options);
    problem.into_iter().collect()
}

/// What a cell shows of `value`, on one line: a text as it is, a yes or no, a number, a
/// list's items one after the other, a data asset by its name.
fn cell_text(value: &Value, data_asset: bool) -> String {
    match value {
        Value::String(text) if data_asset && text.is_empty() => "None".into(),
        Value::String(text) if data_asset => shown_name(text, Some(ContentKind::Data)),
        Value::String(text) => text.replace(['\r', '\n'], " "),
        Value::Bool(yes) => if *yes { "True" } else { "False" }.into(),
        Value::Number(ron::Number::Integer(whole)) => whole.to_string(),
        Value::Number(number) => number.into_f64().to_string(),
        Value::Seq(items) if items.is_empty() => "None".into(),
        Value::Seq(items) => items.iter().map(|item| cell_text(item, data_asset)).collect::<Vec<_>>().join(", "),
        other => ron::to_string(other).unwrap_or_default(),
    }
}

/// The columns after a row's name: the fields of its kind, or what its rows give where
/// the game has no such kind. Each with the name shown.
fn columns(table: &DataTable, list: Option<&FieldList>) -> Vec<(String, String)> {
    match list {
        Some(list) => list.defaults.iter().map(|(name, _)| (name.clone(), list.display_name(name))).collect(),
        None => {
            let names: BTreeSet<&String> = table.rows.iter().flat_map(|row| row.fields.keys()).collect();
            names.into_iter().map(|name| (name.clone(), name.clone())).collect()
        }
    }
}

/// What the `nth` row shows in each column, and in which colour: its value, the kind's
/// default (dimmed), one the kind can't read (the warning colour).
fn cells(row: &TableRow, columns: &[(String, String)], list: Option<&FieldList>) -> Vec<(String, egui::Color32)> {
    let cell = |name: &String| {
        let data_asset = list.is_some_and(|list| list.data.contains_key(name));
        match (row.fields.get(name), list) {
            (Some(value), Some(list)) if !list.fits(name, value) => (cell_text(value, false), theme::WARNING),
            (Some(value), _) => (cell_text(value, data_asset), theme::TEXT),
            (None, list) => (list.and_then(|list| list.default_of(name)).map_or_else(String::new, |value| cell_text(value, data_asset)), theme::TEXT_DIM),
        }
    };
    columns.iter().map(|(name, _)| cell(name)).collect()
}

fn small(ui: &mut egui::Ui, icon: &str, hint: &str, enabled: bool) -> bool {
    let button = egui::Button::new(egui::RichText::new(icon).size(14.0)).frame(false);
    ui.add_enabled(enabled, button).on_hover_text(hint).on_disabled_hover_text(hint).clicked()
}

/// Its rows in a grid, found by Search rows; + Row and the chosen row's buttons over it.
fn grid(ui: &mut egui::Ui, one: &mut OpenTable, search: &mut String, list: Option<&FieldList>) {
    let chosen = one.row.filter(|nth| *nth < one.now.rows.len());
    let count = one.now.rows.len();
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new("ROWS").font(theme::bold(11.0)).color(theme::TEXT_DIM));
        theme::search_field(ui, search, "Search rows", 200.0);
        ui.add_space(6.0);
        // The chosen row's buttons, over the grid as in Unreal's Data Table editor.
        let keys = |command: Key, hint: &str| shortcuts::with_keys(ui.ctx(), hint, command);
        let rename = keys(Key::Menu(MenuCommand::Rename), "Rename the chosen row");
        let (duplicate, delete) = (keys(Key::Menu(MenuCommand::Duplicate), "Duplicate the chosen row"), keys(Key::Menu(MenuCommand::Delete), "Delete the chosen row"));
        if let (true, Some(nth)) = (small(ui, icons::ARROW_UP, "Move Up", chosen.is_some_and(|nth| nth > 0)), chosen) {
            one.move_row(nth, true);
        }
        if let (true, Some(nth)) = (small(ui, icons::ARROW_DOWN, "Move Down", chosen.is_some_and(|nth| nth + 1 < count)), chosen) {
            one.move_row(nth, false);
        }
        if let (true, Some(nth)) = (small(ui, icons::PENCIL_SIMPLE, &rename, chosen.is_some()), chosen) {
            one.renaming = Some((nth, one.now.rows[nth].name.clone()));
        }
        if let (true, Some(nth)) = (small(ui, icons::COPY, &duplicate, chosen.is_some()), chosen) {
            one.duplicate(nth);
        }
        if let (true, Some(nth)) = (small(ui, icons::TRASH, &delete, chosen.is_some()), chosen) {
            one.delete(nth);
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button(format!("{}  Row", icons::PLUS)).on_hover_text("A row after the chosen one, of its kind's defaults").clicked() {
                one.add_row();
            }
        });
    });
    ui.add_space(2.0);
    let columns = columns(&one.now, list);
    let find = search.trim().to_lowercase();
    let all_cells: Vec<Vec<(String, egui::Color32)>> = one.now.rows.iter().map(|row| cells(row, &columns, list)).collect();
    let found = |nth: &usize| {
        let row = &one.now.rows[*nth];
        find.is_empty() || row.name.to_lowercase().contains(&find) || all_cells[*nth].iter().any(|(text, _)| text.to_lowercase().contains(&find))
    };
    let shown: Vec<usize> = (0..one.now.rows.len()).filter(found).collect();
    let width = NUMBER + NAME + CELL * columns.len() as f32;
    let mut clicked = None;
    // Room under it for the sideways scroll bar; the rows' own scrolling kept within it.
    let room = (ui.available_height() - 12.0).max(60.0);
    egui::ScrollArea::horizontal().id_salt(("table grid", one.path.as_str())).auto_shrink([false, false]).max_height(room).show(ui, |ui| {
        ui.set_min_width(width);
        ui.spacing_mut().item_spacing.y = 0.0;
        header(ui, width, &columns, list);
        let mut rows = egui::ScrollArea::vertical().id_salt(("table rows", one.path.as_str())).auto_shrink([false, false]).max_height((room - ROW_HEIGHT).max(ROW_HEIGHT));
        if let Some(at) = one.row.and_then(|nth| shown.iter().position(|found| *found == nth)).filter(|_| one.reveal) {
            rows = rows.vertical_scroll_offset(((at as f32 - 2.0) * ROW_HEIGHT).max(0.0));
        }
        one.reveal = false;
        rows.show_rows(ui, ROW_HEIGHT, shown.len(), |ui, range| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for at in range {
                let nth = shown[at];
                if let Some(click) = grid_row(ui, one, nth, at, width, &all_cells[nth], &columns) {
                    clicked = Some(click);
                }
            }
        });
        if shown.is_empty() {
            ui.add_space(6.0);
            ui.weak(if one.now.rows.is_empty() { "No rows yet: + Row adds one." } else { "No row has that in it" });
        }
    });
    match clicked {
        Some((nth, true)) => one.renaming = Some((nth, one.now.rows[nth].name.clone())),
        Some((nth, false)) => {
            one.commit_naming();
            one.row = Some(nth);
        }
        None => {}
    }
}

/// The grid's first line: the columns' names.
fn header(ui: &mut egui::Ui, width: f32, columns: &[(String, String)], list: Option<&FieldList>) {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, ROW_HEIGHT), egui::Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }
    let painter = ui.painter();
    painter.rect_filled(rect, 3.0, theme::BG_SECTION);
    let text = |x: f32, room: f32, text: &str| {
        let galley = theme::fitted(ui, text, theme::bold(11.5), theme::TEXT_DIM, room, 1);
        painter.galley(egui::pos2(x, rect.center().y - galley.size().y / 2.0), galley, theme::TEXT_DIM);
    };
    text(rect.left() + 8.0, NUMBER - 10.0, "#");
    text(rect.left() + NUMBER + 6.0, NAME - 12.0, "Row Name");
    for (nth, (_, shown)) in columns.iter().enumerate() {
        let x = rect.left() + NUMBER + NAME + nth as f32 * CELL;
        painter.vline(x, rect.y_range(), egui::Stroke::new(1.0_f32, theme::BG_WIDGET));
        text(x + 6.0, CELL - 12.0, shown);
    }
    // What the code says of the field under the mouse.
    if let (Some(at), Some(list)) = (response.hover_pos(), list) {
        let nth = ((at.x - rect.left() - NUMBER - NAME) / CELL).floor();
        let field = (nth >= 0.0).then(|| columns.get(nth as usize)).flatten();
        if let Some((name, shown)) = field {
            let tip = list.info(name).tooltip.trim();
            response.on_hover_text(if tip.is_empty() { format!("{shown} ({name})") } else { format!("{shown} ({name})\n{tip}") });
        }
    }
}

/// The `nth` row of the grid, the `at`th shown. Gives it if it was clicked, and whether
/// twice.
fn grid_row(ui: &mut egui::Ui, one: &mut OpenTable, nth: usize, at: usize, width: f32, cells: &[(String, egui::Color32)], columns: &[(String, String)]) -> Option<(usize, bool)> {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, ROW_HEIGHT), egui::Sense::click());
    let chosen = one.row == Some(nth);
    let name_rect = egui::Rect::from_min_size(rect.min + egui::vec2(NUMBER + 2.0, 1.0), egui::vec2(NAME - 4.0, ROW_HEIGHT - 2.0));
    if let Some((_, typed)) = one.renaming.as_mut().filter(|(renamed, _)| *renamed == nth) {
        let edit = ui.put(name_rect, egui::TextEdit::singleline(typed).id(ui.id().with(("row name", nth))));
        if !edit.has_focus() && !edit.lost_focus() {
            edit.request_focus();
        }
        let (enter, escape) = ui.input(|i| (i.key_pressed(egui::Key::Enter), i.key_pressed(egui::Key::Escape)));
        if escape {
            one.renaming = None;
        } else if enter || edit.lost_focus() {
            let typed = typed.clone();
            one.renaming = None;
            one.rename(nth, &typed);
        }
    }
    if ui.is_rect_visible(rect) {
        let fill = match () {
            _ if chosen => theme::SELECTED,
            _ if response.hovered() => theme::BG_WIDGET,
            _ if at % 2 == 1 => theme::BG_SECTION,
            _ => egui::Color32::TRANSPARENT,
        };
        let painter = ui.painter();
        painter.rect_filled(rect, 3.0, fill);
        let text = |x: f32, room: f32, text: &str, colour: egui::Color32| {
            let galley = theme::fitted(ui, text, egui::FontId::proportional(13.0), colour, room, 1);
            painter.galley(egui::pos2(x, rect.center().y - galley.size().y / 2.0), galley, colour);
        };
        let number = (nth + 1).to_string();
        painter.text(egui::pos2(rect.left() + NUMBER - 8.0, rect.center().y), egui::Align2::RIGHT_CENTER, number, egui::FontId::proportional(11.5), theme::TEXT_DIM);
        if one.renaming.as_ref().is_none_or(|(renamed, _)| *renamed != nth) {
            text(rect.left() + NUMBER + 6.0, NAME - 12.0, &one.now.rows[nth].name, if chosen { egui::Color32::WHITE } else { theme::TEXT });
        }
        for (column, (shown, colour)) in cells.iter().enumerate() {
            let x = rect.left() + NUMBER + NAME + column as f32 * CELL;
            painter.vline(x, rect.y_range(), egui::Stroke::new(1.0_f32, theme::BG_WIDGET));
            text(x + 6.0, CELL - 12.0, shown, *colour);
        }
    }
    // The whole of the cell under the mouse.
    let response = match response.hover_pos() {
        Some(at) => {
            let column = ((at.x - rect.left() - NUMBER - NAME) / CELL).floor();
            match (column >= 0.0).then(|| cells.get(column as usize).zip(columns.get(column as usize))).flatten() {
                Some(((shown, _), (_, name))) if !shown.is_empty() => response.on_hover_text(format!("{name}: {shown}")),
                _ => response,
            }
        }
        None => response,
    };
    if response.double_clicked() {
        Some((nth, true))
    } else if response.clicked() {
        Some((nth, false))
    } else {
        None
    }
}

/// The chosen row's name and fields, as Properties' rows. Gives whether a name is being
/// typed in its Row Name box, and a problem to be said.
fn row_settings(ui: &mut egui::Ui, one: &mut OpenTable, search: &mut String, list: Option<&FieldList>, (files, options): (&Files, &mut DetailsViewOptions), commands: &mut Commands) -> (bool, Option<String>) {
    let Some(nth) = one.row.filter(|nth| *nth < one.now.rows.len()) else {
        ui.add_space(12.0);
        ui.vertical_centered(|ui| ui.weak("Choose a row above to see its settings."));
        return (false, None);
    };
    let name = one.now.rows[nth].name.clone();
    let mut typing = false;
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(format!("ROW {}", nth + 1)).font(theme::bold(11.0)).color(theme::TEXT_DIM));
        ui.add_space(8.0);
        ui.label("Row Name");
        typing = name_box(ui, &name, &mut one.naming);
    });
    ui.add_space(2.0);
    let kind = one.now.kind.clone();
    let row = &one.now.rows[nth];
    let used = |name: &String, value: &Value| list.is_some_and(|list| list.has(name) && list.fits(name, value));
    let (before, unused): (BTreeMap<_, _>, BTreeMap<_, _>) = row.fields.clone().into_iter().partition(|(name, value)| used(name, value));
    let mut after = before.clone();
    // Each row's own, as are its sections' folds.
    let of = egui::Id::new(("data table row", one.path.as_str(), name.as_str()));
    ui.push_id((one.path.as_str(), name.as_str()), |ui| {
        details::settings(ui, PANEL, search, options, files, &mut |panel: &mut Panel| {
            if let Some(list) = list {
                panel.data((&kind, list), &mut after, of, commands);
            }
            if !unused.is_empty() {
                panel.section("Not Used", "", |ui, _| unused_rows(ui, &unused, list));
            }
            false
        })
    });
    let names = before.keys().chain(after.keys().filter(|name| !before.contains_key(*name)));
    let changes: Vec<(String, Option<Value>)> = names.filter(|name| before.get(*name) != after.get(*name)).map(|name| (name.clone(), after.get(name).cloned())).collect();
    if let (Some(list), [(field, _), others @ ..]) = (list, &changes[..]) {
        let label = match others.len() {
            0 => format!("Edit {}", list.display_name(field)),
            more => format!("Edit {} Settings", more + 1),
        };
        one.edit(nth, &changes, &label);
    }
    (typing, None)
}

/// The Row Name box of the row called `name`: what's typed is kept in `naming` with that
/// name, to become its name once typing ends (`OpenTable::commit_naming`); Esc gives it
/// up. Gives whether it has the keys.
fn name_box(ui: &mut egui::Ui, name: &str, naming: &mut Option<(String, String)>) -> bool {
    let mut typed = naming.as_ref().filter(|(was, _)| was == name).map_or_else(|| name.to_owned(), |(_, typed)| typed.clone());
    let hint = "Its name, as game code finds it (tables.row), in any case; another row's name gets a number";
    let edit = ui.add(egui::TextEdit::singleline(&mut typed).id(ui.id().with("table row name")).desired_width(f32::INFINITY)).on_hover_text(hint);
    if edit.has_focus() || edit.lost_focus() {
        *naming = Some((name.to_owned(), typed));
    }
    if edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        *naming = None;
    }
    edit.has_focus()
}

/// What the row says that the game doesn't read, as it's written: a field its kind has no
/// more, or a value of another kind than it takes.
fn unused_rows(ui: &mut egui::Ui, unused: &BTreeMap<String, Value>, list: Option<&FieldList>) {
    ui.add(egui::Label::new(egui::RichText::new("In the file, but not read by the game. Kept as it is.").color(theme::TEXT_DIM)).wrap());
    egui::Grid::new("unused").num_columns(2).show(ui, |ui| {
        for (name, value) in unused {
            let why = match list.is_some_and(|list| list.has(name)) {
                true => "Another kind of value than this field takes: its default is used",
                false => "Its kind of data has no such field",
            };
            ui.label(name).on_hover_text(why);
            let written = ron::to_string(value).unwrap_or_default();
            ui.add(egui::Label::new(egui::RichText::new(&written).color(theme::TEXT_DIM)).truncate()).on_hover_text(&written);
            ui.end_row();
        }
    });
}

fn run(world: &mut World, act: Act) {
    let state = &mut *world.resource_mut::<EditorState>();
    let open = &mut state.data.tables;
    let shown = open.shown;
    let Some(one) = open.open.get_mut(shown) else { return };
    match act {
        Act::Show(at) => {
            one.commit_naming();
            one.finish();
            open.shown = at;
        }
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
        Act::HideReimported => one.reimported = None,
        Act::Reimport => {
            let path = one.path.clone();
            reimport(world, &path);
        }
        Act::Export => {
            let path = one.path.clone();
            choose_export(world, &path);
        }
        Act::Close(path) => {
            let Some(one) = open.find(&path) else { return };
            one.commit_naming();
            one.finish();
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
    let Some(path) = tables(world).closing.clone() else { return };
    let name = shown_name(&path, Some(ContentKind::DataTable));
    let (mut save_it, mut close_it, mut cancel) = (false, false, false);
    let modal = egui::Modal::new("unsaved data table".into()).show(ctx, |ui| {
        ui.set_width(340.0);
        ui.label(egui::RichText::new(format!("Save the changes to {name}?")).font(theme::bold(15.0)));
        ui.add_space(4.0);
        ui.label("They're lost if you don't.");
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            save_it = theme::tool_button(ui, "Save", theme::ACCENT_FILL, true).clicked();
            close_it = ui.button("Don't save").clicked();
            cancel = ui.button("Cancel").clicked();
        });
    });
    cancel |= modal.should_close();
    if save_it {
        close_it = save(world, &path);
        cancel = !close_it; // why not is a toast
    }
    // Closed without saving while playing: the game has what's saved again.
    let playing = is_playing(world);
    let saved = tables(world).find(&path).filter(|one| close_it && playing && one.played != one.saved).map(|one| one.saved.to_text());
    if let Some(Ok(text)) = saved {
        tell_game(world, &path, &text);
    }
    let open = tables(world);
    if close_it {
        open.close(&path);
    }
    if close_it || cancel {
        open.closing = None;
    }
}

#[cfg(test)]
#[path = "table_tab_tests.rs"]
mod tests;
