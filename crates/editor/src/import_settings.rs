//! The **Import Settings** tab: how the model, texture or sound chosen in Assets is read
//! (`nos_engine::import`), beside Properties and with its rows. (Unreal: the import
//! settings in an asset's own editor; Unity: those in the Inspector.)
//!
//! - A change counts at once, once it's let go of: the settings file beside the asset is
//!   written and all that uses the asset has it. There's nothing to save.
//! - Each asset has undo steps of its own here, which Undo and Redo take while the tab
//!   has the keys (clicked last), as the Data File tab's.
//! - A settings file that can't be read is said and never written over by itself.

use std::{collections::BTreeMap, path::Path};

use bevy::prelude::*;
use bevy_egui::egui;
use nos_engine::{
    import::{
        reimport::Reimports, settings_file, ImportSettings, Mipmaps, ModelCollision, ModelImport, SoundDecoding, SoundImport, TextureFilter, TextureHolds,
        TextureImport, UpAxis, LARGEST_CHOICES, SCALES,
    },
    project::{ProjectRendering, ProjectSettings},
};
use serde::{de::DeserializeOwned, Serialize};

use crate::{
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

/// The asset shown.
struct Shown {
    path: String,
    /// As its rows show them.
    now: ImportSettings,
    /// As its file says.
    saved: ImportSettings,
    /// Its settings file can't be read, and why.
    unreadable: Option<String>,
    looked: f64,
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
}

impl ImportSettingsTab {
    pub fn has_keys(&self) -> bool {
        self.focused && self.shown.is_some()
    }

    pub fn lose_keys(&mut self) {
        self.focused = false;
    }

    /// What Undo and Redo would do while it has the keys.
    pub fn steps_now(&self) -> (Option<String>, Option<String>) {
        let steps = self.shown.as_ref().and_then(|shown| self.steps.get(&shown.path));
        let label = |steps: &[Step]| steps.last().map(|step| step.label.clone());
        steps.map_or((None, None), |steps| (label(&steps.undo), label(&steps.redo)))
    }

    /// The tab isn't drawn: a change not let go of yet is dropped with it.
    pub fn not_drawn(&mut self) {
        (self.focused, self.busy, self.shown) = (false, false, None);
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
            (Some(shown), _) if time - shown.looked >= LOOK_EVERY && shown.now == shown.saved => shown.path.clone(),
            _ => return,
        };
        if !root.join(&path).is_file() {
            self.shown = None; // deleted
            return;
        }
        let Some(usual) = ImportSettings::usual(&path) else { return };
        let (settings, unreadable) = match ImportSettings::load(&root.join(&path)) {
            Ok(settings) => (settings, None),
            Err(why) => (usual, Some(why)),
        };
        // Changed by another program: a step of its own, so Undo can take it back.
        if let Some(before) = self.shown.take().filter(|shown| shown.path == path && shown.unreadable.is_none() && unreadable.is_none() && shown.saved != settings) {
            self.add_step(&path, "Change of the File".into(), before.saved);
        }
        self.shown = Some(Shown { path, now: settings.clone(), saved: settings, unreadable, looked: time });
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

/// Undo or Redo while the tab has the keys.
pub fn undo_or_redo(world: &mut World, redo: bool) {
    undo_or_redo_in(world, &assets_root(), redo);
}

fn undo_or_redo_in(world: &mut World, root: &Path, redo: bool) {
    let tab = &mut world.resource_mut::<EditorState>().into_inner().import_settings;
    let Some(shown) = tab.shown.as_ref().filter(|shown| shown.now == shown.saved && shown.unreadable.is_none()) else { return };
    let (path, before) = (shown.path.clone(), shown.saved.clone());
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

/// Writes `settings` beside the asset and has what uses it read it again. Gives whether
/// they could be written; if not, says why, and they're as they were.
fn apply(world: &mut World, root: &Path, path: &str, settings: &ImportSettings) -> bool {
    let written = settings.save(&root.join(path));
    let state = &mut *world.resource_mut::<EditorState>();
    let shown = state.import_settings.shown.as_mut().filter(|shown| shown.path == path);
    if let Err(why) = written {
        if let Some(shown) = shown {
            shown.now = shown.saved.clone();
        }
        state.toasts.push(ToastKind::Fail, format!("Couldn't keep the import settings of {path}"), why);
        return false;
    }
    if let Some(shown) = shown {
        (shown.now, shown.saved, shown.unreadable) = (settings.clone(), settings.clone(), None);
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

fn tab_in(ui: &mut egui::Ui, world: &mut World, root: &Path) {
    property_menu::start_frame_of(ui.ctx(), PANEL, || world.get_resource_mut::<bevy_egui::EguiClipboard>()?.get_text());
    let mut state = world.resource_mut::<EditorState>();
    let chosen = state.content.selected().map(str::to_owned);
    let mut tab = std::mem::take(&mut state.import_settings);
    crate::data_assets::take_focus(ui, &mut tab.focused);
    let time = ui.input(|i| i.time);
    tab.follow(root, chosen.as_deref(), time);
    let mut act = None;
    let mut change = None;
    if tab.shown.is_some() {
        act = header(ui, &tab, world);
        change = rows(ui, &mut tab, world);
    } else {
        ui.add_space(24.0);
        ui.vertical_centered(|ui| ui.weak("Choose a model, a texture or a sound in Assets\nto see how its file is read."));
    }
    let path = tab.shown.as_ref().map(|shown| shown.path.clone()).unwrap_or_default();
    world.resource_mut::<EditorState>().import_settings = tab;
    if let Some((label, before, settings)) = change {
        if apply(world, root, &path, &settings) {
            world.resource_mut::<EditorState>().import_settings.add_step(&path, label, before);
        }
    }
    match act {
        Some(Act::Reimport) => reimport_asset(world, &path),
        Some(Act::Reveal) => world.resource_mut::<EditorState>().content.reveal(&path),
        Some(Act::StartOver) => {
            if let Some(usual) = ImportSettings::usual(&path) {
                apply(world, root, &path, &usual);
            }
        }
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
    let warn = |ui: &mut egui::Ui, text: String| drop(ui.add(egui::Label::new(egui::RichText::new(format!("{}  {text}", icons::WARNING)).color(theme::WARNING)).wrap()));
    if world.get_resource::<Reimports>().is_some_and(|all| all.after_stop().any(|path| path == shown.path)) {
        warn(ui, "It's in the level that plays: what's changed here is seen after Stop.".into());
    }
    if let Some(why) = &shown.unreadable {
        let file = settings_file(Path::new(file_name(&shown.path)));
        warn(ui, format!("{} can't be read, so it's read as usual: {why}", file.display()));
        if ui.button("Start Over").on_hover_text("Deletes that file: everything as usual").clicked() {
            act = Some(Act::StartOver);
        }
    }
    ui.add_space(2.0);
    act
}

/// The rows. Gives what's changed once it's let go of: what it's called, and the settings
/// before and after.
fn rows(ui: &mut egui::Ui, tab: &mut ImportSettingsTab, world: &mut World) -> Option<(String, ImportSettings, ImportSettings)> {
    let shown = tab.shown.as_mut()?;
    let mut options = world.get_resource_or_init::<DetailsViewOptions>().clone();
    let project = world.get_resource::<ProjectSettings>().map(|project| project.rendering.clone()).unwrap_or_default();
    let (readable, path) = (shown.unreadable.is_none(), shown.path.clone());
    let now = &mut shown.now;
    ui.add_enabled_ui(readable, |ui| ui.push_id(&path, |ui| {
        details::settings(ui, PANEL, &mut tab.search, &mut options, &Files::default(), &mut |panel: &mut Panel| {
            match &mut *now {
                ImportSettings::Model(model) => model_rows(panel, model, &project),
                ImportSettings::Texture(texture) => texture_rows(panel, texture, &project, &path),
                ImportSettings::Sound(sound) => sound_rows(panel, sound),
            }
            false
        });
    }));
    world.get_resource_or_init::<DetailsViewOptions>().set_if_neq(options);
    let ctx = ui.ctx();
    tab.busy = ctx.dragged_id().is_some() || ctx.memory(|m| m.focused().is_some()) || ctx.input(|i| i.pointer.any_down());
    if tab.busy || !readable || shown.now == shown.saved {
        return None;
    }
    Some((changed(&shown.saved, &shown.now), shown.saved.clone(), shown.now.clone()))
}

/// What a change is called in Undo: the one setting it's of.
fn changed(before: &ImportSettings, after: &ImportSettings) -> String {
    let quality = |a: (TextureFilter, Mipmaps, u32), b: (TextureFilter, Mipmaps, u32)| [("Up Close", a.0 != b.0), ("Mipmaps", a.1 != b.1), ("Largest Side", a.2 != b.2)];
    let all: Vec<(&str, bool)> = match (before, after) {
        (ImportSettings::Model(a), ImportSettings::Model(b)) => {
            let (of_a, of_b) = (&a.textures, &b.textures);
            let mut all = vec![("Scale", a.scale != b.scale), ("Up Axis", a.up_axis != b.up_axis), ("Solid As", a.collision != b.collision)];
            all.extend(quality((of_a.filter, of_a.mipmaps, of_a.largest), (of_b.filter, of_b.mipmaps, of_b.largest)));
            all
        }
        (ImportSettings::Texture(a), ImportSettings::Texture(b)) => {
            let mut all = vec![("Holds", a.holds != b.holds)];
            all.extend(quality((a.filter, a.mipmaps, a.largest), (b.filter, b.mipmaps, b.largest)));
            all
        }
        _ => vec![("Unpacked", true)],
    };
    let names: Vec<&str> = all.into_iter().filter(|(_, changed)| *changed).map(|(name, _)| name).collect();
    match names[..] {
        [one] => format!("Edit {one}"),
        _ => format!("Edit {} Import Settings", names.len()),
    }
}

fn model_rows(panel: &mut Panel, model: &mut ModelImport, project: &ProjectRendering) {
    let usual = ModelImport::default();
    panel.section("Model", "scale size up axis solid collision", |ui, _| {
        grid(ui, "import model", |ui| {
            let hint = "Times the size the file has: 0.01 for one made in centimetres. An object's own Scale is times this";
            field(ui, "Scale", hint, &mut model.scale, &usual.scale, |ui, scale| {
                ui.add(number_field::number(ui, scale, 0.01, SCALES, "").max_decimals(4));
            });
            let hint = "Which way is up in the file. Blender's exporter writes Y up (its +Y Up is on unless changed); a model lying on its back was made with Z up";
            list(ui, "Up Axis", hint, &mut model.up_axis, &[(UpAxis::Y, "Y (as exported)"), (UpAxis::Z, "Z (stand it up)")]);
            let hint = "What each of its parts is solid as while playing. An object's own Solid, when off (Properties > Physics), counts first. \
                        One with Simulate Physics always has shapes without dents: hulls, or boxes with Box here";
            let choices = [
                (ModelCollision::Triangles, "What's drawn"),
                (ModelCollision::Hull, "Hull (no dents)"),
                (ModelCollision::Box, "Box"),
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

fn texture_rows(panel: &mut Panel, texture: &mut TextureImport, project: &ProjectRendering, path: &str) {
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

fn sound_rows(panel: &mut Panel, sound: &mut SoundImport) {
    panel.section("Sound", "unpacked loaded streamed stream memory", |ui, _| {
        grid(ui, "import sound", |ui| {
            let hint = "When Loaded: ready to play at once, about 20 MB a minute. While It Plays: only as big as its file, for music and long ambience. \
                        Whether it repeats is each object's own setting (Properties > Sound)";
            let choices = [(SoundDecoding::WhenLoaded, "When Loaded"), (SoundDecoding::WhilePlaying, "While It Plays")];
            list(ui, "Unpacked", hint, &mut sound.decoding, &choices);
        });
    });
}

/// A row with a dropdown of `choices`, its first what's usual.
fn list<T: Copy + PartialEq + Serialize + DeserializeOwned>(ui: &mut egui::Ui, name: &str, hint: &str, value: &mut T, choices: &[(T, &str)]) {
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
