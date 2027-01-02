//! What the tabs that edit a file of `assets/` as a whole share: the file as it is here
//! and as it's saved, the undo steps, its file looked at now and then, Save, and the
//! questions they ask (closing one with changes, a file changed outside). The Data Table
//! tab (`table_tab`), the Curve tab (`curve_tab`) and the Physics Material tab
//! (`physics_material_tab`) keep a [`Document`] each; the Data
//! File tab (`data_assets`) keeps its own, which edits a file's text in place, and shares
//! the questions. (Unreal: an asset editor's transactions, its dirty mark, Save, and
//! "Save Content" on closing.)

use std::{
    path::Path,
    time::SystemTime,
};

use bevy_egui::egui;
use nos_engine::{actor::DataTable, curve::Curve, physics::material::PhysicsMaterial};

use crate::theme::{self, icons};

/// How many undo steps each keeps.
pub(crate) const STEPS: usize = 200;

/// How often the shown one's file is looked at, in seconds.
pub(crate) const LOOK_EVERY: f64 = 1.0;

/// A kind of file a [`Document`] edits: read and written whole.
pub(crate) trait DocumentFile: Clone + PartialEq + Default {
    fn load(path: &Path) -> Result<Self, String>;
    fn save(&self, path: &Path) -> Result<(), String>;
    fn to_text(&self) -> Result<String, String>;
    fn from_text(text: &str) -> Result<Self, String>;
}

impl DocumentFile for DataTable {
    fn load(path: &Path) -> Result<Self, String> {
        DataTable::load(path)
    }
    fn save(&self, path: &Path) -> Result<(), String> {
        DataTable::save(self, path)
    }
    fn to_text(&self) -> Result<String, String> {
        DataTable::to_text(self)
    }
    fn from_text(text: &str) -> Result<Self, String> {
        DataTable::from_text(text)
    }
}

impl DocumentFile for Curve {
    fn load(path: &Path) -> Result<Self, String> {
        Curve::load(path)
    }
    fn save(&self, path: &Path) -> Result<(), String> {
        Curve::save(self, path)
    }
    fn to_text(&self) -> Result<String, String> {
        Curve::to_text(self)
    }
    fn from_text(text: &str) -> Result<Self, String> {
        Curve::from_text(text)
    }
}

impl DocumentFile for PhysicsMaterial {
    fn load(path: &Path) -> Result<Self, String> {
        PhysicsMaterial::load(path)
    }
    fn save(&self, path: &Path) -> Result<(), String> {
        PhysicsMaterial::save(self, path)
    }
    fn to_text(&self) -> Result<String, String> {
        PhysicsMaterial::to_text(self)
    }
    fn from_text(text: &str) -> Result<Self, String> {
        PhysicsMaterial::from_text(text)
    }
}

/// What it was, to go back (or on) to, and what that undoes.
#[derive(Clone)]
pub(crate) struct Step<T> {
    pub label: String,
    pub was: T,
}

/// What became of an open one's file outside the editor, where that can't be taken over.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Outside<T> {
    /// It says something else now, and there are unsaved changes here.
    Changed(T),
    /// It can't be read, and why.
    Unreadable(String),
}

/// When the file at `path` of `root` was last changed.
pub(crate) fn stamp_of(root: &Path, path: &str) -> Option<SystemTime> {
    std::fs::metadata(root.join(path)).and_then(|meta| meta.modified()).ok()
}

/// A file of `assets/` open in a tab: as it is here and as it's saved, its undo steps,
/// and what became of its file.
pub(crate) struct Document<T> {
    /// Its file's path in `assets/`.
    pub path: String,
    pub now: T,
    /// As its file was when it was last read or written.
    pub saved: T,
    /// When its file was last changed, as last read or written, and when it was last
    /// looked at.
    pub stamp: Option<SystemTime>,
    pub looked: f64,
    /// Its file isn't there any more.
    pub gone: bool,
    pub outside: Option<Outside<T>>,
    pub undo: Vec<Step<T>>,
    pub redo: Vec<Step<T>>,
    /// As it was before the change being made (dragged, typed, clicked), and what that
    /// change is called: an undo step once it's let go of ([`Document::finish`]).
    pub held: Option<(T, String)>,
    /// What the game that's playing has read.
    pub played: T,
}

impl<T: DocumentFile> Document<T> {
    /// The file at `path` of `root`; why not if it can't be read.
    pub fn open(root: &Path, path: &str) -> Result<Self, String> {
        let file = T::load(&root.join(path))?;
        Ok(Self {
            path: path.to_owned(),
            saved: file.clone(),
            now: file,
            stamp: stamp_of(root, path),
            looked: f64::NEG_INFINITY,
            gone: false,
            outside: None,
            undo: Vec::new(),
            redo: Vec::new(),
            held: None,
            played: T::default(),
        })
    }

    pub fn unsaved(&self) -> bool {
        self.now != self.saved
    }

    pub fn can_save(&self) -> bool {
        self.unsaved() || self.gone
    }

    pub fn add_step(&mut self, label: String, before: T) {
        self.undo.push(Step { label, was: before });
        if self.undo.len() > STEPS {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    /// It was `before` until now, the change called `label`; part of the change held, if
    /// one is.
    pub fn hold(&mut self, before: T, label: &str) {
        if self.held.is_none() && before != self.now {
            self.held = Some((before, label.to_owned()));
        }
    }

    /// The change being made is over: an undo step, unless it came back to where it began.
    pub fn finish(&mut self) {
        let Some((before, label)) = self.held.take() else { return };
        if before != self.now {
            self.add_step(label, before);
        }
    }

    /// Goes a step back, or on again; gives whether it did. Not while a change is being
    /// made.
    pub fn undo_or_redo(&mut self, redo: bool) -> bool {
        if self.held.is_some() {
            return false;
        }
        let (from, to) = if redo { (&mut self.redo, &mut self.undo) } else { (&mut self.undo, &mut self.redo) };
        let Some(step) = from.pop() else { return false };
        to.push(Step { label: step.label, was: std::mem::replace(&mut self.now, step.was) });
        true
    }

    /// Goes back to what's saved, as a step of its own.
    pub fn go_back_to_saved(&mut self) {
        self.finish();
        if self.unsaved() {
            let before = std::mem::replace(&mut self.now, self.saved.clone());
            self.add_step("Back to the Saved File".into(), before);
        }
    }

    /// Shows what the file says now instead, as a step of its own.
    pub fn use_files(&mut self, file: T) {
        self.held = None;
        let before = std::mem::replace(&mut self.now, file.clone());
        if before != self.now {
            self.add_step("Change of the File".into(), before);
        }
        (self.saved, self.outside) = (file, None);
    }

    /// What's here is kept, and saving writes over the file changed outside ("Keep Mine").
    pub fn keep_mine(&mut self) {
        if let Some(Outside::Changed(file)) = self.outside.take() {
            self.saved = file;
        }
    }

    /// Now and then (`time`, in seconds), [`look_now`](Self::look_now). Only its file's
    /// time is asked each time, the file read only once it changed.
    pub fn look(&mut self, root: &Path, time: f64) -> bool {
        if time - self.looked < LOOK_EVERY || self.held.is_some() {
            return false;
        }
        self.looked = time;
        self.look_now(root)
    }

    /// Looks whether its file was changed or deleted outside the editor. Gives true if it
    /// shows what the file says now.
    pub fn look_now(&mut self, root: &Path) -> bool {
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
        match T::load(&root.join(&self.path)) {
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

    /// Writes its file, unless that says something else by now (`tab`: where the person
    /// chooses then).
    pub fn save(&mut self, root: &Path, tab: &str) -> Result<(), String> {
        self.finish();
        self.look_now(root);
        match &self.outside {
            Some(Outside::Unreadable(why)) => return Err(format!("{} isn't written over, as it can't be read now: {why}", self.path)),
            Some(Outside::Changed(_)) => return Err(format!("{} was changed outside the editor: choose which to keep in the {tab} tab", self.path)),
            None => {}
        }
        self.now.save(&root.join(&self.path)).map_err(|why| format!("Couldn't save {}: {why}", self.path))?;
        (self.saved, self.gone, self.stamp) = (self.now.clone(), false, stamp_of(root, &self.path));
        Ok(())
    }

    /// `correct` done to its text, the saved one and every step's.
    pub fn correct(&mut self, correct: impl Fn(&str) -> String) {
        let steps = self.undo.iter_mut().chain(&mut self.redo).map(|step| &mut step.was);
        let held = self.held.iter_mut().map(|(was, _)| was);
        for file in steps.chain(held).chain([&mut self.now, &mut self.saved]) {
            let Ok(text) = file.to_text() else { continue };
            let new = correct(&text);
            if new != text {
                if let Ok(new) = T::from_text(&new) {
                    *file = new;
                }
            }
        }
    }
}

/// What the person answered to "Save the changes?".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Answer {
    Save,
    DontSave,
    Cancel,
}

/// "Save the changes to `name`?", closing one with some: its answer, once given. `id`
/// tells one tab's window from another's.
pub(crate) fn ask_to_save(ctx: &egui::Context, id: &'static str, name: &str) -> Option<Answer> {
    let mut answer = None;
    let modal = egui::Modal::new(egui::Id::new(id)).show(ctx, |ui| {
        ui.set_width(340.0);
        ui.label(egui::RichText::new(format!("Save the changes to {name}?")).font(theme::bold(15.0)));
        ui.add_space(4.0);
        ui.label("They're lost if you don't.");
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            if theme::tool_button(ui, "Save", theme::ACCENT_FILL, true).clicked() {
                answer = Some(Answer::Save);
            }
            if ui.button("Don't save").clicked() {
                answer = Some(Answer::DontSave);
            }
            if ui.button("Cancel").clicked() {
                answer = Some(Answer::Cancel);
            }
        });
    });
    answer.or(modal.should_close().then_some(Answer::Cancel))
}

/// What the person chose about a file changed outside while there are unsaved changes
/// here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OutsideChoice {
    /// Show the file's ("Use the File's"), undo bringing back what was here.
    UseFiles,
    /// Keep what's here ("Keep Mine"), saving then writing over the file.
    KeepMine,
}

/// A warning line of a tab.
pub(crate) fn warn(ui: &mut egui::Ui, text: &str) {
    ui.add(egui::Label::new(egui::RichText::new(format!("{}  {text}", icons::WARNING)).color(theme::WARNING)).wrap());
}

/// What became of an open one's file (`outside`, `gone`: it isn't there any more), said
/// over its tab, with the choice where its file changed and there are changes here.
pub(crate) fn outside_notice<T>(ui: &mut egui::Ui, outside: Option<&Outside<T>>, gone: bool) -> Option<OutsideChoice> {
    let mut choice = None;
    match outside {
        Some(Outside::Unreadable(why)) => warn(ui, &format!("Its file can't be read now, so it won't be written over: {why}")),
        Some(Outside::Changed(_)) => {
            warn(ui, "Its file was changed outside the editor, and there are unsaved changes here.");
            ui.horizontal(|ui| {
                if ui.button("Use the File's").on_hover_text("Undo brings back what's here").clicked() {
                    choice = Some(OutsideChoice::UseFiles);
                }
                if ui.button("Keep Mine").on_hover_text("Saving then writes over the file").clicked() {
                    choice = Some(OutsideChoice::KeepMine);
                }
            });
        }
        None if gone => warn(ui, "Its file isn't there any more. Save makes it again."),
        None => {}
    }
    choice
}
