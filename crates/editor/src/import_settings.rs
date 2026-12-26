//! The **Import Settings** tab: how the model, texture or sound chosen in Assets is read
//! (`nos_engine::import`), beside Properties and with its rows. (Unreal: the import
//! settings in an asset's own editor; Unity: those in the Inspector.)
//!
//! - A change counts at once, once it's let go of: the settings file beside the asset is
//!   written and all that uses the asset has it. There's nothing to save.
//! - Each asset has undo steps of its own here, which Undo and Redo take while the tab
//!   has the keys (clicked last), as the Data File tab's. A model's are the same in the
//!   Model tab (`model_tab`), which has these rows too.
//! - A settings file that can't be read is said and never written over by itself.

use std::{collections::BTreeMap, path::Path, time::SystemTime};

use bevy::prelude::*;
use bevy_egui::egui;
use nos_engine::{
    import::{
        reimport::{events_changed, points_changed, Reimports}, settings_file, ImportSettings, LoopRegion, Mipmaps, ModelCollision, ModelImport, ModelImports, SoundDecoding, SoundImport, SubtitleLine, TextureFilter, TextureHolds,
        TextureImport, UpAxis, LARGEST_CHOICES, SCALES,
    },
    project::{ProjectRendering, ProjectSettings},
    sound::{is_sound_file, wave::SoundHeader, SoundFile},
};
use serde::{de::DeserializeOwned, Serialize};

use crate::{
    array_field::{self, Array},
    asset_picker::{dropdown_button, dropdown_menu},
    content::{after_move, file_name, kind_of, shown_name},
    details::{self, field, grid, Files, Panel},
    details_view::DetailsViewOptions,
    import::{read_again, reimport_asset, ImportedFrom},
    layout::EditorTab,
    number_field, property_menu,
    theme::{self, icons},
    toast::ToastKind,
    ui::{assets_root, EditorState},
};

/// How many undo steps each asset keeps.
const STEPS: usize = 100;

/// How often the shown one's settings file is looked at, in seconds.
const LOOK_EVERY: f64 = 1.0;

/// Width of a row's dropdown.
const DROPDOWN: f32 = 200.0;

/// The settings to go back (or on) to, and what that undoes.
#[derive(Clone, Debug)]
struct Step {
    label: String,
    settings: ImportSettings,
}

#[derive(Debug, Default)]
struct Steps {
    undo: Vec<Step>,
    redo: Vec<Step>,
}

/// An asset's settings as a tab shows them.
pub(crate) struct Shown {
    pub path: String,
    /// As its rows show them.
    pub now: ImportSettings,
    /// As its file says.
    pub saved: ImportSettings,
    /// Its settings file can't be read, and why.
    pub unreadable: Option<String>,
    looked: f64,
    /// While something is dragged: as they were before that.
    held: Option<ImportSettings>,
}

impl Shown {
    /// Those of the asset `path`, read at `time`; none for one without such settings.
    pub fn read(root: &Path, path: &str, time: f64) -> Option<Self> {
        let usual = ImportSettings::usual(path)?;
        let (settings, unreadable) = match ImportSettings::load(&root.join(path)) {
            Ok(settings) => (settings, None),
            Err(why) => (usual, Some(why)),
        };
        Some(Self { path: path.to_owned(), now: settings.clone(), saved: settings, unreadable, looked: time, held: None })
    }

    /// Nothing is being changed, so its file can be looked at again, and wasn't a while.
    fn is_due(&self, time: f64) -> bool {
        time - self.looked >= LOOK_EVERY && self.now == self.saved
    }

    #[cfg(test)]
    pub fn look_soon(&mut self) {
        self.looked = -10.0;
    }

    /// After a tab drew them, `before` as they were then: whether something is dragged.
    pub fn hold(&mut self, before: ImportSettings, dragged: bool) {
        if !dragged {
            self.held = None;
        } else if self.held.is_none() {
            self.held = Some(before);
        }
    }

    /// What was changed and isn't written yet: what that's called, and the settings then,
    /// for [`change`]. A point or event left without a name has the one it had.
    pub fn changed(&mut self) -> Option<(String, ImportSettings)> {
        if self.now == self.saved {
            return None;
        }
        if self.unreadable.is_some() {
            self.now = self.saved.clone();
            return None;
        }
        if let ImportSettings::Model(model) = &mut self.now {
            let saved = if let ImportSettings::Model(saved) = &self.saved { saved.clone() } else { default() };
            let name = |now: &mut String, before: Option<&String>, usual: &str| {
                *now = match now.trim() {
                    "" => before.map_or(usual, String::as_str).to_owned(),
                    name => name.to_owned(),
                };
            };
            model.points.iter_mut().enumerate().for_each(|(nth, point)| name(&mut point.name, saved.points.get(nth).map(|saved| &saved.name), "Point"));
            model.events.iter_mut().enumerate().for_each(|(nth, event)| name(&mut event.name, saved.events.get(nth).map(|saved| &saved.name), "Event"));
        }
        (self.now != self.saved).then(|| (what_changed(&self.saved, &self.now), self.now.clone()))
    }

    /// As [`Shown::changed`], once their tab isn't drawn any more: what's still dragged is
    /// dropped.
    pub fn let_go(&mut self) -> Option<(String, ImportSettings)> {
        if let Some(before) = self.held.take() {
            self.now = before;
        }
        self.changed()
    }

    /// A model's, as its rows show them.
    pub fn model(&self) -> ModelImport {
        if let ImportSettings::Model(model) = &self.now { model.clone() } else { default() }
    }

    /// The model's as its file was last read with them: not what's still being changed,
    /// nor what waits for Stop.
    pub fn as_read(&self, world: &World) -> ModelImport {
        let saved = || if let ImportSettings::Model(model) = &self.saved { model.clone() } else { default() };
        world.get_resource::<ModelImports>().map_or_else(saved, |read| read.of(&self.path))
    }
}

/// The tab's state.
#[derive(Default)]
pub struct ImportSettingsTab {
    shown: Option<Shown>,
    steps: BTreeMap<String, Steps>,
    search: String,
    /// The tab was clicked last: Undo and Redo are its own.
    focused: bool,
    /// A setting is being dragged or typed into: that's of the asset shown, also if
    /// another was chosen meanwhile.
    busy: bool,
    /// The sound shown's length, for its loop region.
    sound: SoundLength,
}

impl ImportSettingsTab {
    #[cfg(test)]
    pub fn look_soon(&mut self) {
        self.shown.iter_mut().for_each(Shown::look_soon);
    }

    /// The asset the keys are for, while the tab has them.
    pub fn with_keys(&self) -> Option<&str> {
        self.shown.as_ref().filter(|_| self.focused).map(|shown| shown.path.as_str())
    }

    pub fn lose_keys(&mut self) {
        self.focused = false;
    }

    /// What Undo and Redo would do to the settings of the asset `path`.
    pub fn steps_of(&self, path: &str) -> (Option<String>, Option<String>) {
        let steps = self.steps.get(path);
        let label = |steps: &[Step]| steps.last().map(|step| step.label.clone());
        steps.map_or((None, None), |steps| (label(&steps.undo), label(&steps.redo)))
    }

    /// Shows the asset chosen in Assets, if it has import settings; else goes on with the
    /// one before. Its file is read when it's another, and now and then after.
    fn follow(&mut self, root: &Path, chosen: Option<&str>, time: f64) {
        if self.busy {
            return;
        }
        let chosen = chosen.filter(|path| ImportSettings::usual(path).is_some() && root.join(path).is_file());
        let path = match (&self.shown, chosen) {
            (Some(shown), Some(path)) if shown.path != path => path.to_owned(),
            (None, Some(path)) => path.to_owned(),
            (Some(shown), _) if shown.is_due(time) => shown.path.clone(),
            _ => return,
        };
        if !root.join(&path).is_file() {
            self.shown = None; // deleted
            return;
        }
        let Some(new) = Shown::read(root, &path, time) else { return };
        if let Some(before) = self.shown.take().filter(|shown| shown.path == path) {
            self.changed_outside(&before, &new);
        }
        self.shown = Some(new);
    }

    /// Looks now and then whether the file of `shown`, in another tab, was changed.
    pub(crate) fn look_again(&mut self, root: &Path, shown: &mut Shown, time: f64) {
        if !shown.is_due(time) {
            return;
        }
        if let Some(new) = Shown::read(root, &shown.path, time) {
            self.changed_outside(shown, &new);
            *shown = new;
        }
    }

    /// Changed by another program: a step of its own, so Undo can take it back. One only,
    /// if two tabs show the asset.
    fn changed_outside(&mut self, before: &Shown, new: &Shown) {
        const LABEL: &str = "Change of the File";
        if before.unreadable.is_some() || new.unreadable.is_some() || before.saved == new.saved {
            return;
        }
        let last = self.steps.get(&new.path).and_then(|steps| steps.undo.last());
        if !last.is_some_and(|step| step.label == LABEL && step.settings == before.saved) {
            self.add_step(&new.path, LABEL.into(), before.saved.clone());
        }
    }

    fn add_step(&mut self, path: &str, label: String, before: ImportSettings) {
        let steps = self.steps.entry(path.to_owned()).or_default();
        steps.redo.clear();
        steps.undo.push(Step { label, settings: before });
        if steps.undo.len() > STEPS {
            steps.undo.remove(0);
        }
    }
}

/// The tab isn't drawn: what was typed counts, what's still dragged is dropped.
pub fn not_drawn(world: &mut World) {
    not_drawn_in(world, &assets_root());
}

/// The editor closes, or opens another level: what's typed and isn't written yet is kept.
pub fn keep_typed(world: &mut World) {
    let_go(world, &assets_root());
}

fn not_drawn_in(world: &mut World, root: &Path) {
    let_go(world, root);
    let tab = &mut world.resource_mut::<EditorState>().into_inner().import_settings;
    (tab.focused, tab.busy, tab.shown, tab.sound) = (false, false, None, default());
}

fn let_go(world: &mut World, root: &Path) {
    let shown = world.resource_mut::<EditorState>().into_inner().import_settings.shown.as_mut();
    if let Some((path, (label, settings))) = shown.and_then(|shown| Some((shown.path.clone(), shown.let_go()?))) {
        change(world, root, &path, label, &settings);
    }
}

/// Shows the import settings of the asset `path` in `assets/`.
pub fn open(world: &mut World, path: &str) {
    let state = &mut *world.resource_mut::<EditorState>();
    state.content.select(path);
    state.level_has_keys();
    state.content.lose_keys();
    state.import_settings.focused = true;
    state.open_tab = Some(EditorTab::ImportSettings);
}

/// After a file or folder was moved or renamed in Assets.
pub fn follow_move(world: &mut World, from: &str, to: &str) {
    let tab = &mut world.resource_mut::<EditorState>().into_inner().import_settings;
    tab.steps = std::mem::take(&mut tab.steps).into_iter().map(|(path, steps)| (after_move(&path, from, to).unwrap_or(path), steps)).collect();
    if let Some(shown) = &mut tab.shown {
        shown.path = after_move(&shown.path, from, to).unwrap_or(std::mem::take(&mut shown.path));
    }
}

/// Undo or Redo of the asset's settings whose tab has the keys.
pub fn undo_or_redo(world: &mut World, redo: bool) {
    undo_or_redo_in(world, &assets_root(), redo);
}

pub(crate) fn undo_or_redo_in(world: &mut World, root: &Path, redo: bool) {
    let state = &mut *world.resource_mut::<EditorState>();
    let Some(path) = state.settings_with_keys().map(str::to_owned) else { return };
    if shown_of(state, &path).any(|shown| shown.now != shown.saved || shown.unreadable.is_some()) {
        return; // something is being changed
    }
    let Some(before) = shown_of(state, &path).next().map(|shown| shown.saved.clone()) else { return };
    let tab = &mut state.import_settings;
    let Some(steps) = tab.steps.get_mut(&path) else { return };
    let (from, to) = if redo { (&mut steps.redo, &mut steps.undo) } else { (&mut steps.undo, &mut steps.redo) };
    let Some(step) = from.pop() else { return };
    to.push(Step { label: step.label.clone(), settings: before });
    if !apply(world, root, &path, &step.settings) {
        // It couldn't be written: as if nothing was undone.
        let tab = &mut world.resource_mut::<EditorState>().into_inner().import_settings;
        if let Some(steps) = tab.steps.get_mut(&path) {
            let (from, to) = if redo { (&mut steps.redo, &mut steps.undo) } else { (&mut steps.undo, &mut steps.redo) };
            to.pop();
            from.push(step);
        }
    }
}

/// The settings of the asset `path` in every tab that shows them.
fn shown_of<'a>(state: &'a mut EditorState, path: &'a str) -> impl Iterator<Item = &'a mut Shown> {
    let here = state.import_settings.shown.as_mut().filter(move |shown| shown.path == path);
    here.into_iter().chain(state.models.settings_of(path)).chain(state.textures.settings_of(path)).chain(state.sounds.settings_of(path))
}

/// Changes the settings of the asset `path`, as a step called `label` for Undo. Nothing
/// if it's gone.
pub(crate) fn change(world: &mut World, root: &Path, path: &str, label: String, settings: &ImportSettings) {
    if !root.join(path).is_file() {
        return;
    }
    let before = shown_of(world.resource_mut::<EditorState>().into_inner(), path).next().map(|shown| shown.saved.clone());
    if let (Some(before), true) = (before, apply(world, root, path, settings)) {
        world.resource_mut::<EditorState>().import_settings.add_step(path, label, before);
    }
}

/// Settings that can't be read are deleted: all as usual.
pub(crate) fn start_over(world: &mut World, root: &Path, path: &str) {
    if let Some(usual) = ImportSettings::usual(path) {
        apply(world, root, path, &usual);
    }
}

/// Writes `settings` beside the asset and has what uses it read it again, if that's
/// needed. Gives whether they could be written; if not, says why, and they're as they
/// were.
fn apply(world: &mut World, root: &Path, path: &str, settings: &ImportSettings) -> bool {
    let written = settings.save(&root.join(path));
    let state = &mut *world.resource_mut::<EditorState>();
    if let Err(why) = written {
        shown_of(state, path).for_each(|shown| shown.now = shown.saved.clone());
        state.toasts.push(ToastKind::Fail, format!("Couldn't keep the import settings of {path}"), why);
        return false;
    }
    // Only what's added to the file is another: it's read the same.
    let mut added = None;
    for shown in shown_of(state, path) {
        if let (ImportSettings::Model(before), ImportSettings::Model(after), None) = (&shown.saved, settings, &shown.unreadable) {
            added = before.reads_as(after).then(|| after.clone());
        }
        (shown.now, shown.saved, shown.unreadable) = (settings.clone(), settings.clone(), None);
    }
    if let Some(model) = added {
        points_changed(world, path, &model.points);
        events_changed(world, path, &model.events);
        return true;
    }
    state.importing.for_settings.insert(path.to_owned());
    if !read_again(world, path) {
        world.resource_mut::<EditorState>().importing.for_settings.remove(path);
    }
    true
}

// ---------------------------------------------------------------------------
// The tab
// ---------------------------------------------------------------------------

/// This panel's name for what's kept between frames (`property_menu`, `details_view`).
const PANEL: &str = "import settings";

enum Act {
    Reimport,
    Reveal,
    StartOver,
}

pub fn import_settings_tab(ui: &mut egui::Ui, world: &mut World) {
    tab_in(ui, world, &assets_root());
}

pub(crate) fn tab_in(ui: &mut egui::Ui, world: &mut World, root: &Path) {
    property_menu::start_frame_of(ui.ctx(), PANEL, || world.get_resource_mut::<bevy_egui::EguiClipboard>()?.get_text());
    let mut state = world.resource_mut::<EditorState>();
    let chosen = state.content.selected().map(str::to_owned);
    let mut tab = std::mem::take(&mut state.import_settings);
    crate::data_assets::take_focus(ui, &mut tab.focused);
    let time = ui.input(|i| i.time);
    tab.follow(root, chosen.as_deref(), time);
    let mut act = None;
    let mut changed = None;
    if tab.shown.is_some() {
        act = header(ui, &tab, world);
        changed = rows(ui, &mut tab, world, root);
    } else {
        ui.add_space(24.0);
        ui.vertical_centered(|ui| ui.weak("Choose a model, a texture or a sound in Assets\nto see how its file is read."));
    }
    let path = tab.shown.as_ref().map(|shown| shown.path.clone()).unwrap_or_default();
    world.resource_mut::<EditorState>().import_settings = tab;
    if let Some((label, settings)) = changed {
        change(world, root, &path, label, &settings);
    }
    match act {
        Some(Act::Reimport) => reimport_asset(world, &path),
        Some(Act::Reveal) => world.resource_mut::<EditorState>().content.reveal(&path),
        Some(Act::StartOver) => start_over(world, root, &path),
        None => {}
    }
    if let Some(failed) = property_menu::end_frame(ui.ctx()) {
        world.resource_mut::<EditorState>().toasts.fail(failed);
    }
}

/// Which asset it is, where it came from, and what's to be known of it.
fn header(ui: &mut egui::Ui, tab: &ImportSettingsTab, world: &World) -> Option<Act> {
    let shown = tab.shown.as_ref()?;
    let mut act = None;
    let kind = kind_of(&shown.path);
    theme::panel_bar(ui, |ui| {
        if theme::icon_button(ui, icons::MAGNIFYING_GLASS, "Show in Assets").clicked() {
            act = Some(Act::Reveal);
        }
        if theme::icon_button(ui, icons::DOWNLOAD_SIMPLE, "Reimport: read its file again, from where it was imported if it's still there").clicked() {
            act = Some(Act::Reimport);
        }
        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
            ui.label(egui::RichText::new(kind.icon()).color(kind.color()));
            let name = egui::RichText::new(shown_name(&shown.path, Some(kind))).strong();
            ui.add(egui::Label::new(name).truncate()).on_hover_text(&shown.path);
        });
    });
    let dim = |ui: &mut egui::Ui, text: String| drop(ui.add(egui::Label::new(egui::RichText::new(text).size(11.5).color(theme::TEXT_DIM)).truncate()));
    dim(ui, shown.path.clone());
    if let Some(from) = world.get_resource::<ImportedFrom>().and_then(|all| all.of(&shown.path)) {
        dim(ui, format!("Imported from {}", from.display()));
    }
    if notices(ui, world, shown) {
        act = Some(Act::StartOver);
    }
    ui.add_space(2.0);
    act
}

/// What's wrong with an asset's settings, or makes them wait. Gives true if Start Over
/// was clicked ([`start_over`]).
pub(crate) fn notices(ui: &mut egui::Ui, world: &World, shown: &Shown) -> bool {
    let warn = |ui: &mut egui::Ui, text: String| drop(ui.add(egui::Label::new(egui::RichText::new(format!("{}  {text}", icons::WARNING)).color(theme::WARNING)).wrap()));
    if world.get_resource::<Reimports>().is_some_and(|all| all.after_stop().any(|path| path == shown.path)) {
        warn(ui, "It's in the level that plays: what's changed here is seen after Stop.".into());
    }
    let Some(why) = &shown.unreadable else { return false };
    let file = settings_file(Path::new(file_name(&shown.path)));
    warn(ui, format!("{} can't be read, so it's read as usual: {why}", file.display()));
    ui.button("Start Over").on_hover_text("Deletes that file: everything as usual").clicked()
}

/// The rows. Gives what's changed once it's let go of: what it's called, and the settings
/// then.
fn rows(ui: &mut egui::Ui, tab: &mut ImportSettingsTab, world: &mut World, root: &Path) -> Option<(String, ImportSettings)> {
    let shown = tab.shown.as_mut()?;
    let mut options = world.get_resource_or_init::<DetailsViewOptions>().clone();
    let project = world.get_resource::<ProjectSettings>().map(|project| project.rendering.clone()).unwrap_or_default();
    let (readable, path) = (shown.unreadable.is_none(), shown.path.clone());
    let length = tab.sound.of(root, &path, world);
    let before = shown.now.clone();
    let now = &mut shown.now;
    ui.add_enabled_ui(readable, |ui| ui.push_id(&path, |ui| {
        details::settings(ui, PANEL, &mut tab.search, &mut options, &Files::default(), &mut |panel: &mut Panel| {
            match &mut *now {
                ImportSettings::Model(model) => model_rows(panel, model, &project),
                ImportSettings::Texture(texture) => texture_rows(panel, texture, &project, &path),
                ImportSettings::Sound(sound) => sound_rows(panel, sound, length),
            }
            false
        });
    }));
    world.get_resource_or_init::<DetailsViewOptions>().set_if_neq(options);
    let dragged = is_dragging_in(ui);
    shown.hold(before, dragged);
    tab.busy = dragged || is_typing_in(ui) || ui.input(|i| i.pointer.any_down());
    if tab.busy { None } else { shown.changed() }
}

/// Whether something in the tab drawn in `ui` is typed into: not in another panel.
pub(crate) fn is_typing_in(ui: &egui::Ui) -> bool {
    ui.memory(|m| m.focused()).is_some_and(|typed| is_in(ui, typed))
}

/// Whether something in the tab drawn in `ui` is being dragged.
pub(crate) fn is_dragging_in(ui: &egui::Ui) -> bool {
    ui.ctx().dragged_id().is_some_and(|dragged| is_in(ui, dragged))
}

fn is_in(ui: &egui::Ui, widget: egui::Id) -> bool {
    let at = ui.ctx().read_response(widget);
    at.is_none_or(|at| at.layer_id == ui.layer_id() && ui.max_rect().intersects(at.rect))
}

/// What a change is called in Undo: the one setting it's of.
pub(crate) fn what_changed(before: &ImportSettings, after: &ImportSettings) -> String {
    let quality = |a: (TextureFilter, Mipmaps, u32), b: (TextureFilter, Mipmaps, u32)| [("Up Close", a.0 != b.0), ("Mipmaps", a.1 != b.1), ("Largest Side", a.2 != b.2)];
    let all: Vec<(&str, bool)> = match (before, after) {
        (ImportSettings::Model(a), ImportSettings::Model(b)) if a.reads_as(b) && a.events == b.events => return list_changed_how("Point", &a.points, &b.points, |point| &point.name),
        (ImportSettings::Model(a), ImportSettings::Model(b)) if a.reads_as(b) && a.points == b.points => return list_changed_how("Event", &a.events, &b.events, |event| &event.name),
        (ImportSettings::Model(a), ImportSettings::Model(b)) => {
            let (of_a, of_b) = (&a.textures, &b.textures);
            let mut all = vec![("Scale", a.scale != b.scale), ("Up Axis", a.up_axis != b.up_axis), ("Solid As", a.collision != b.collision), ("Points", a.points != b.points), ("Events", a.events != b.events)];
            all.extend(quality((of_a.filter, of_a.mipmaps, of_a.largest), (of_b.filter, of_b.mipmaps, of_b.largest)));
            all
        }
        (ImportSettings::Texture(a), ImportSettings::Texture(b)) => {
            let mut all = vec![("Holds", a.holds != b.holds)];
            all.extend(quality((a.filter, a.mipmaps, a.largest), (b.filter, b.mipmaps, b.largest)));
            all
        }
        (ImportSettings::Sound(a), ImportSettings::Sound(b)) => {
            vec![("Unpacked", a.decoding != b.decoding), ("Loop Region", a.loop_region != b.loop_region), ("Subtitles", a.subtitles != b.subtitles)]
        }
        _ => vec![("Import Settings", true)],
    };
    let names: Vec<&str> = all.into_iter().filter(|(_, changed)| *changed).map(|(name, _)| name).collect();
    match names[..] {
        [one] => format!("Edit {one}"),
        _ => format!("Edit {} Import Settings", names.len()),
    }
}

/// What a change of a model's points or events, each a `kind`, is called in Undo.
fn list_changed_how<T: PartialEq>(kind: &str, before: &[T], after: &[T], name: impl Fn(&T) -> &String) -> String {
    let first_other = |of: &[T], from: &[T]| of.iter().enumerate().find(|(nth, one)| from.get(*nth) != Some(*one)).map(|(_, one)| name(one).clone()).unwrap_or_default();
    match after.len() as i32 - before.len() as i32 {
        1 => format!("Add {kind} {}", first_other(after, before)),
        -1 => format!("Delete {kind} {}", first_other(before, after)),
        0 => match before.iter().zip(after).filter(|(a, b)| a != b).collect::<Vec<_>>()[..] {
            [(a, b)] if name(a) != name(b) => format!("Rename {kind} {} to {}", name(a), name(b)),
            [(_, one)] => format!("Edit {kind} {}", name(one)),
            _ => format!("Edit {kind}s"),
        },
        _ => format!("Edit {kind}s"),
    }
}

pub(crate) fn model_rows(panel: &mut Panel, model: &mut ModelImport, project: &ProjectRendering) {
    let usual = ModelImport::default();
    panel.section("Model", "scale size up axis solid collision hull box sphere capsule", |ui, _| {
        grid(ui, "import model", |ui| {
            let hint = "Times the size the file has: 0.01 for one made in centimetres. An object's own Scale is times this";
            field(ui, "Scale", hint, &mut model.scale, &usual.scale, |ui, scale| {
                ui.add(number_field::number(ui, scale, 0.01, SCALES, "").max_decimals(4));
            });
            let hint = "Which way is up in the file. Blender's exporter writes Y up (its +Y Up is on unless changed); a model lying on its back was made with Z up";
            list(ui, "Up Axis", hint, &mut model.up_axis, &[(UpAxis::Y, "Y (as exported)"), (UpAxis::Z, "Z (stand it up)")]);
            let hint = "What each of its parts is solid as while playing: its triangles, or a simple shape round it, which costs less and \
                        doesn't catch on small things. Parts of the file named UCX_ (hull), UBX_ (box), USP_ (sphere) or UCP_ (capsule), \
                        made in Blender, are used instead (but for Not solid) and aren't drawn. An object's Collision Filter (Properties > \
                        Collision) counts first. One with Simulate Physics always has shapes without dents: hulls, or the shape chosen here";
            let choices = [
                (ModelCollision::Triangles, "What's drawn"),
                (ModelCollision::Hull, "Hull (no dents)"),
                (ModelCollision::Box, "Box"),
                (ModelCollision::Sphere, "Sphere"),
                (ModelCollision::Capsule, "Capsule"),
                (ModelCollision::None, "Not solid"),
            ];
            list(ui, "Solid As", hint, &mut model.collision, &choices);
        });
    });
    panel.section("Textures Inside", "up close blocky smooth mipmaps largest side size", |ui, _| {
        grid(ui, "import model textures", |ui| {
            let textures = &mut model.textures;
            quality_rows(ui, (&mut textures.filter, &mut textures.mipmaps, &mut textures.largest), project, true);
        });
    });
}

pub(crate) fn texture_rows(panel: &mut Panel, texture: &mut TextureImport, project: &ProjectRendering, path: &str) {
    panel.section("Texture", "up close blocky smooth mipmaps largest side size holds colour data normal map", |ui, _| {
        grid(ui, "import texture", |ui| {
            let can_shrink = !path.to_ascii_lowercase().ends_with(".ktx2");
            quality_rows(ui, (&mut texture.filter, &mut texture.mipmaps, &mut texture.largest), project, can_shrink);
            let hint = "What its numbers are. Automatic: as what uses it says (a normal or roughness map is data, the rest colours). \
                        Data, as Blender's Non-Color: for a normal map, heights or noise used where a colour is expected";
            let choices = [(TextureHolds::Automatic, "Automatic"), (TextureHolds::Colour, "Colours"), (TextureHolds::Data, "Data")];
            list(ui, "Holds", hint, &mut texture.holds, &choices);
        });
    });
}

fn quality_rows(ui: &mut egui::Ui, (filter, mipmaps, largest): (&mut TextureFilter, &mut Mipmaps, &mut u32), project: &ProjectRendering, can_shrink: bool) {
    let hint = "How it looks up close: its pixels as blocks, or blurred together. Project Setting: as Project Settings > Rendering has it for all";
    let of_project = format!("Project Setting ({})", if project.force_nearest_textures { "Blocky" } else { "Smooth" });
    list(ui, "Up Close", hint, filter, &[(TextureFilter::Project, of_project.as_str()), (TextureFilter::Blocky, "Blocky"), (TextureFilter::Smooth, "Smooth")]);
    let hint = "Smaller copies of it for far away, which keep it from flickering there. Off for text and pictures seen from near only";
    let of_project = format!("Project Setting ({})", if project.mipmaps { "On" } else { "Off" });
    list(ui, "Mipmaps", hint, mipmaps, &[(Mipmaps::Project, of_project.as_str()), (Mipmaps::On, "On"), (Mipmaps::Off, "Off")]);
    let hint = match can_shrink {
        true => "Its longest side at most: a bigger one is halved until it fits, for less memory and the PS2's look (256 and less). The file stays as it is",
        false => "A .ktx2 is ready for the graphics card, so it's always as big as it is",
    };
    let names: Vec<(u32, String)> = LARGEST_CHOICES.iter().map(|side| (*side, if *side == 0 { "As it is".to_owned() } else { format!("{side} px") })).collect();
    let mut names: Vec<(u32, &str)> = names.iter().map(|(side, name)| (*side, name.as_str())).collect();
    let other = format!("{largest} px");
    if !names.iter().any(|(side, _)| side == largest) {
        names.push((*largest, &other)); // written in the file by hand
    }
    field(ui, "Largest Side", hint, largest, &0, |ui, side| {
        ui.add_enabled_ui(can_shrink, |ui| dropdown(ui, "Largest Side", side, &names));
    });
}

/// How long a sound is, from its file's header (`SoundHeader`), read again when its file
/// changes. One whose file doesn't say (an .mp3 without the frame that says it) is loaded
/// whole to know, as the engine plays it then.
#[derive(Default)]
pub(crate) struct SoundLength {
    path: String,
    /// Its file's size and when it was written, when its header was read.
    stamp: Option<(u64, SystemTime)>,
    header: Option<SoundHeader>,
    held: Option<Handle<SoundFile>>,
}

impl SoundLength {
    /// How long the sound at `path` in `root` is, in seconds, once that's known.
    pub(crate) fn of(&mut self, root: &Path, path: &str, world: &World) -> Option<f64> {
        if !is_sound_file(path) {
            *self = default();
            return None;
        }
        let full = root.join(path);
        let stamp = std::fs::metadata(&full).ok().and_then(|about| Some((about.len(), about.modified().ok()?)));
        if self.path != path || self.stamp != stamp {
            *self = Self { path: path.to_owned(), stamp, header: SoundHeader::read(&full), held: None };
        }
        if let Some(length) = self.header.and_then(|header| header.length) {
            return Some(length);
        }
        if self.held.is_none() {
            self.held = world.get_resource::<AssetServer>().map(|server| server.load(path.to_owned()));
        }
        world.get_resource::<Assets<SoundFile>>()?.get(self.held.as_ref()?).map(SoundFile::length)
    }
}

/// A sound's rows; `length` its own, in seconds, if it's known.
pub(crate) fn sound_rows(panel: &mut Panel, sound: &mut SoundImport, length: Option<f64>) {
    panel.section("Sound", "unpacked loaded streamed stream memory loop region start end", |ui, _| {
        grid(ui, "import sound", |ui| {
            let hint = "When Loaded: ready to play at once, about 20 MB a minute. While It Plays: only as big as its file, for music and long ambience. \
                        Whether it repeats is each object's own setting (Properties > Sound)";
            let choices = [(SoundDecoding::WhenLoaded, "When Loaded"), (SoundDecoding::WhilePlaying, "While It Plays")];
            list(ui, "Unpacked", hint, &mut sound.decoding, &choices);
            loop_rows(ui, &mut sound.loop_region, length);
        });
    });
    subtitle_rows(panel, &mut sound.subtitles, length);
}

/// Subtitles: the lines a voice says, each its text, from a time into it, for some
/// seconds (Unreal: a Sound Wave's Subtitles, its `FSubtitleCue`s).
fn subtitle_rows(panel: &mut Panel, lines: &mut Vec<SubtitleLine>, length: Option<f64>) {
    panel.section("Subtitles", "subtitles lines text voice says said time seconds caption", |ui, _| {
        grid(ui, "import sound subtitles", |ui| {
            let hint = "What it says, as lines each shown from a time into it: as it plays (placed, from game code or in a sequence) each \
                        is told to the game's classes (on_subtitle) for its widget to show";
            let longest = length.map_or(f32::MAX, |length| length as f32);
            // A new one after the last, where there's room.
            let next = lines.iter().map(|line| line.time + line.seconds.max(1.0)).fold(0.0, f32::max).min(longest);
            let new = SubtitleLine { time: next, ..default() };
            let array = Array { id: "subtitles", of: ui.id(), label: "Lines", hint, enabled: true, default: &[], new, within: None };
            array_field::array_with_children(
                ui,
                array,
                lines,
                |ui, id, line| array_field::text(ui, id, &mut line.text, "What's said", None, str::to_owned),
                |ui, id, line| {
                    let hint = "Seconds into the sound where it's shown";
                    if let Some(time) = details::element_number_row(ui, id.with("time"), "Time", hint, line.time, 0.0, 0.0..=longest, " s") {
                        line.time = time;
                    }
                    let hint = "How long it's shown. 0: until the next line or the sound's end. Never past the next line";
                    if let Some(seconds) = details::element_number_row(ui, id.with("seconds"), "Seconds", hint, line.seconds, 0.0, 0.0..=600.0, " s") {
                        line.seconds = seconds;
                    }
                },
            );
        });
    });
}

/// Loop Region, and its start and end in seconds. Only what's changed here is set right
/// (a region from the file that's out of its range is shown as it is, and kept).
fn loop_rows(ui: &mut egui::Ui, region: &mut Option<LoopRegion>, length: Option<f64>) {
    // The least a region is by its numbers: the engine needs a sample.
    const LEAST: f64 = 0.001;
    let hint = "Only a part of it loops. Where it loops (Properties > Sound: Looping, without a pause between repeats), it's played once \
                to the region's end, then from its start to its end over and over, without a gap; played once, it's heard whole. Off: all of it loops";
    let mut on = region.is_some();
    // Turned on, it's all of the sound: not until its length is known.
    let can = on || length.is_some();
    field(ui, "Loop Region", hint, &mut on, &false, |ui, on| {
        drop(ui.add_enabled(can, egui::Checkbox::without_text(on)).on_disabled_hover_text("Its length isn't known yet: it's being read"));
    });
    match (on, region.is_some(), length) {
        (true, false, Some(length)) => *region = Some(LoopRegion { start: 0.0, end: length }),
        (false, true, _) => *region = None,
        _ => {}
    }
    let on = region.is_some();
    let before = region.unwrap_or(LoopRegion { start: 0.0, end: length.unwrap_or(0.0) });
    let mut now = before;
    let longest = length.unwrap_or(f64::MAX);
    let hint = "Seconds from its start where the region starts: what's before it is heard once, as the loop begins";
    field(ui, "Loop Start", hint, &mut now.start, &0.0, |ui, start| {
        let range = 0.0..=(before.end - LEAST).max(0.0);
        ui.add_enabled(on, number_field::number(ui, start, 0.001, range, " s").max_decimals(5).clamp_existing_to_range(false));
    });
    let hint = "Seconds from its start where it goes round to Loop Start again. Past its end: its end";
    let all = length.unwrap_or(before.end);
    field(ui, "Loop End", hint, &mut now.end, &all, |ui, end| {
        let range = (before.start + LEAST)..=longest.max(before.start + LEAST);
        ui.add_enabled(on, number_field::number(ui, end, 0.001, range, " s").max_decimals(5).clamp_existing_to_range(false));
    });
    if on && now != before {
        // (What was changed, by its box or its reset arrow: the other end is moved if it must.)
        now.start = now.start.max(0.0);
        if now.start != before.start {
            now.end = now.end.max(now.start + LEAST);
        } else {
            now.start = now.start.min((now.end - LEAST).max(0.0));
        }
        *region = Some(now);
    }
}

/// A row with a dropdown of `choices`, its first what's usual.
pub(crate) fn list<T: Copy + PartialEq + Serialize + DeserializeOwned>(ui: &mut egui::Ui, name: &str, hint: &str, value: &mut T, choices: &[(T, &str)]) {
    let Some((usual, _)) = choices.first() else { return };
    field(ui, name, hint, value, usual, |ui, value| dropdown(ui, name, value, choices));
}

/// A dropdown with a radio button for each choice.
fn dropdown<T: Copy + PartialEq>(ui: &mut egui::Ui, name: &str, value: &mut T, choices: &[(T, &str)]) {
    let popup = ui.id().with(("import settings", name));
    let shown = choices.iter().find(|(each, _)| each == value).map_or("", |(_, name)| *name);
    let button = dropdown_button(ui, popup, shown, theme::TEXT, DROPDOWN);
    dropdown_menu(ui, popup, &button, |ui| {
        ui.set_min_width(DROPDOWN);
        for (each, name) in choices {
            if ui.radio(value == each, *name).clicked() {
                *value = *each;
                ui.memory_mut(|m| m.close_popup());
            }
        }
    });
}

#[cfg(test)]
#[path = "import_settings_tests.rs"]
mod tests;
