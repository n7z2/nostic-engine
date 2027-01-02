//! Physics materials opened in the editor: the **Physics Material** tab, the open ones in a
//! strip at its top. (Unreal: a Physical Material's editor, its settings in a Details
//! panel.)
//!
//! - Its settings as Properties' rows, with their search box: **Physics**, its Friction and
//!   Bounciness, each with how two touching things' are combined (Average / Min / Multiply
//!   / Max, a dropdown with radio buttons); **Surface**, its Surface Type, a dropdown of
//!   Default and the game's surface types (Project Settings > Physics, `project_physics`).
//!   One that isn't of them is shown as written, with a warning, as the game reports it.
//!   A surface type renamed in Project Settings is renamed in the open ones and their files
//!   too ([`follow_surface_rename`]).
//! - As the Curve tab (`curve_tab`, both a [`Document`]): an unsaved change marks it `*`,
//!   Save (Save Level's keys while it has the keys, File > Save Data File) writes it, Undo
//!   and Redo are its own then, closing it or the editor asks, a file changed outside is
//!   read again or asked about. Play reads it as it is here, saved or not, and while
//!   playing the game reads each change once it's let go of
//!   (`read_physics_material_again`), the colliders made of it given its new friction and
//!   bounciness.

use std::{collections::BTreeMap, path::Path};

use bevy::prelude::*;
use bevy_egui::egui;
use nos_engine::{
    level::write_safely,
    physics::material::{read_physics_material_again, rename_surface_in_files, Combine, SurfaceRenamed, PhysicsMaterial, SurfaceTypes, DEFAULT_SURFACE, PHYSICS_MATERIAL_EXTENSION},
};

use crate::{
    content::{after_move, is_fixed, join, shown_name, ContentKind},
    data_assets::{self, DataNow},
    details::{self, is_playing, Files, Panel},
    details_view::DetailsViewOptions,
    document::{self, stamp_of, Answer, Document, OutsideChoice},
    layout::EditorTab,
    menu::MenuCommand,
    number_field,
    references::is_in,
    shortcuts::{self, Command as Key},
    theme::{self, icons},
    ui::EditorState,
};

/// The tab's settings panel, as Properties' are told apart (`details::settings`).
const PANEL: &str = "physics material";

/// The physics materials open in the tab.
#[derive(Default)]
pub struct OpenPhysicsMaterials {
    pub(crate) open: Vec<Document<PhysicsMaterial>>,
    /// The one shown, of `open`.
    shown: usize,
    /// The tab was clicked last: Save, Undo and Redo are its own.
    focused: bool,
    /// Closing this one asks about its changes.
    pub(crate) closing: Option<String>,
    /// What the search box over its settings has.
    search: String,
}

/// Its name, as Assets shows it.
fn name(one: &Document<PhysicsMaterial>) -> String {
    shown_name(&one.path, Some(ContentKind::PhysicsMaterial))
}

impl OpenPhysicsMaterials {
    fn shown(&self) -> Option<&Document<PhysicsMaterial>> {
        self.open.get(self.shown)
    }

    fn find(&mut self, path: &str) -> Option<&mut Document<PhysicsMaterial>> {
        self.open.iter_mut().find(|one| one.path == path)
    }

    /// Whether the keys are the shown one's.
    pub fn has_keys(&self) -> bool {
        self.focused && self.shown().is_some()
    }

    /// Something else was clicked.
    pub fn lose_keys(&mut self) {
        self.focused = false;
    }

    /// The tab isn't drawn: its question goes, and what's being changed is done.
    pub fn not_drawn(&mut self) {
        (self.focused, self.closing) = (false, None);
        self.open.iter_mut().for_each(Document::finish);
    }

    /// Play starts: the game reads them as they are now.
    pub fn hand_over(&mut self) {
        for one in &mut self.open {
            one.finish();
            one.played = one.now.clone();
        }
    }

    /// What the menus and the status bar need to know of them (`OpenDataAssets::now`).
    pub fn now(&self) -> DataNow {
        let shown = self.shown();
        DataNow {
            keys: self.has_keys(),
            shown: shown.map(name),
            can_save: shown.is_some_and(|one| one.can_save()),
            undo: shown.and_then(|one| Some(one.undo.last()?.label.clone())),
            redo: shown.and_then(|one| Some(one.redo.last()?.label.clone())),
            unsaved: self.open.iter().filter(|one| one.unsaved()).map(name).collect(),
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
        self.open.iter_mut().for_each(Document::go_back_to_saved);
    }

    /// Saves all with unsaved changes. Gives the names of those saved, and why not for the
    /// others.
    pub fn save_all(&mut self, root: &Path) -> (Vec<String>, Vec<String>) {
        let (mut saved, mut failed) = (Vec::new(), Vec::new());
        for one in self.open.iter_mut().filter(|one| one.unsaved()) {
            match one.save(root, "Physics Material") {
                Ok(()) => saved.push(name(one)),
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

fn materials(world: &mut World) -> &mut OpenPhysicsMaterials {
    &mut world.resource_mut::<EditorState>().into_inner().data.physics_materials
}

/// Where the files are: where the game reads them from.
fn root(world: &World) -> std::path::PathBuf {
    data_assets::root(world.get_resource())
}

/// Makes a physics material in `folder`, as a physics object's own friction and
/// bounciness are and of the Default surface type, as Unreal's new Physical Material.
/// Gives its path.
pub(crate) fn new_asset(root: &Path, folder: &str) -> Result<String, String> {
    if is_fixed(folder) {
        return Err("Levels and C++ classes have folders of their own".into());
    }
    let first = join(folder, &format!("New Physics Material.{PHYSICS_MATERIAL_EXTENSION}"));
    let taken = |path: &str| root.join(path).exists();
    let path = if taken(&first) { crate::content::copy_name(&first, taken) } else { first };
    let text = PhysicsMaterial::default().to_text()?;
    write_safely(&root.join(&path), &text).map_err(|why| format!("Can't create {path}: {why}"))?;
    Ok(path)
}

/// Opens the physics material at `path` in `assets/` in the tab, or shows it if it's open;
/// says why if it can't be read.
pub fn open(world: &mut World, path: &str) {
    let root = root(world);
    let state = &mut *world.resource_mut::<EditorState>();
    if state.data.physics_materials.find(path).is_none() {
        match Document::open(&root, path) {
            Ok(one) => state.data.physics_materials.open.push(one),
            Err(why) => {
                state.toasts.push(crate::toast::ToastKind::Fail, format!("Couldn't open {path}"), why);
                return;
            }
        }
    }
    let open = &mut state.data.physics_materials;
    open.shown = open.open.iter().position(|one| one.path == path).unwrap_or(0);
    // Shown, it has the keys.
    state.level_has_keys();
    state.content.lose_keys();
    state.data.physics_materials.focused = true;
    state.open_tab = Some(EditorTab::PhysicsMaterial);
}

/// Save Data File while the tab has the keys: the one shown.
pub fn save_shown(world: &mut World) {
    let Some(path) = materials(world).shown().filter(|one| one.can_save()).map(|one| one.path.clone()) else { return };
    save(world, &path);
}

/// Saves the one at `path`; gives whether it could.
fn save(world: &mut World, path: &str) -> bool {
    let root = root(world);
    let state = &mut *world.resource_mut::<EditorState>();
    let Some(one) = state.data.physics_materials.find(path) else { return false };
    let was_gone = one.gone;
    let result = one.save(&root, "Physics Material").map(|()| format!("Saved {}", name(one)));
    if was_gone {
        state.content.look_again();
    }
    let saved = result.is_ok();
    state.toasts.result(result);
    saved
}

/// Save All's part here: those with unsaved changes.
pub fn save_all(world: &mut World) {
    for path in materials(world).unsaved_paths() {
        save(world, &path);
    }
}

/// While playing: what changed here, once it's let go of, is read by the game at once.
pub fn show_to_game(world: &mut World) {
    let changed: Vec<(String, String)> = {
        let Some(state) = world.get_resource::<EditorState>() else { return };
        let changed = state.data.physics_materials.open.iter().filter(|one| one.held.is_none() && one.played != one.now);
        changed.filter_map(|one| Some((one.path.clone(), one.now.to_text().ok()?))).collect()
    };
    for (path, text) in changed {
        tell_game(world, &path, &text);
    }
}

/// Has the game that's playing read `text` for the physics material at `path`.
fn tell_game(world: &mut World, path: &str, text: &str) {
    read_physics_material_again(world, path, text);
    if let (Some(one), Ok(material)) = (materials(world).find(path), PhysicsMaterial::from_text(text)) {
        one.played = material;
    }
}

/// Undo or Redo of the one shown, while the tab has the keys.
pub fn undo_or_redo(world: &mut World, redo: bool) {
    let open = materials(world);
    let shown = open.shown;
    if let Some(one) = open.open.get_mut(shown).filter(|_| open.focused) {
        one.undo_or_redo(redo);
    }
}

/// After a file or folder of `assets/` was moved or renamed here: the open ones follow
/// it. (A physics material names no other file.)
pub fn follow_move(world: &mut World, from: &str, to: &str) {
    let root = root(world);
    for one in &mut materials(world).open {
        if let Some(path) = after_move(&one.path, from, to) {
            one.path = path;
            one.stamp = stamp_of(&root, &one.path);
        }
    }
}

/// A surface type renamed in Project Settings > Physics (`old` to `new`): the physics
/// materials of it (capitals not counting) are given the new name, their files written
/// again, and the open ones here too (as saved, as shown and in their undo steps), as
/// Unreal's physical materials follow a renamed Physical Surface. While playing, the game
/// reads them again at once. What couldn't be read or written is said.
pub fn follow_surface_rename(world: &mut World, old: &str, new: &str) {
    let root = root(world);
    let SurfaceRenamed { renamed, unread, unwritten } = rename_surface_in_files(&root, old, new);
    let is_old = |material: &PhysicsMaterial| material.surface.trim().eq_ignore_ascii_case(old.trim());
    let mut open = Vec::new();
    for one in &mut materials(world).open {
        if renamed.iter().any(|(path, _)| *path == one.path) {
            one.saved.surface = new.to_owned();
            one.stamp = stamp_of(&root, &one.path);
        }
        let steps = one.undo.iter_mut().chain(one.redo.iter_mut()).map(|step| &mut step.was);
        for material in std::iter::once(&mut one.now).chain(one.held.as_mut().map(|(was, _)| was)).chain(steps) {
            if is_old(material) {
                material.surface = new.to_owned();
            }
        }
        open.push(one.path.clone());
    }
    // (The open ones go to the game as they're shown, by themselves: `show_to_game`.)
    if is_playing(world) {
        for (path, text) in renamed.iter().filter(|(path, _)| !open.contains(path)) {
            read_physics_material_again(world, path, text);
        }
    }
    let toasts = &mut world.resource_mut::<EditorState>().toasts;
    if !renamed.is_empty() {
        let count = if renamed.len() == 1 { "1 physics material".to_owned() } else { format!("{} physics materials", renamed.len()) };
        toasts.info(format!("Surface type {} renamed {} in {count}", old.trim(), new.trim()));
    }
    for why in unwritten {
        toasts.fail(format!("A physics material of surface type {} couldn't be written with its new name: {why}", old.trim()));
    }
    // Those that couldn't be read may or may not be of it: said once, all together.
    if !unread.is_empty() {
        let count = if unread.len() == 1 { "1 physics material".to_owned() } else { format!("{} physics materials", unread.len()) };
        toasts.fail(format!("Couldn't read {count}, so it may still name surface type {}: {}", old.trim(), unread.join(", ")));
    }
}

/// Closes those that were deleted: `path`, or in the folder `path`.
pub fn close_deleted(world: &mut World, path: &str) {
    let open = materials(world);
    for gone in open.open.iter().map(|one| one.path.clone()).filter(|one| is_in(one, path)).collect::<Vec<_>>() {
        open.close(&gone);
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

/// The Physics Material tab.
pub fn physics_material_tab(ui: &mut egui::Ui, world: &mut World) {
    let root = root(world);
    tab_in(ui, world, &root);
}

pub(crate) fn tab_in(ui: &mut egui::Ui, world: &mut World, root: &Path) {
    let mut open = std::mem::take(materials(world));
    data_assets::take_focus(ui, &mut open.focused);
    let (mut act, mut said) = (None, None);
    let playing = is_playing(world);
    let listed = world.get_resource::<SurfaceTypes>().cloned().unwrap_or_default();
    let mut options = world.get_resource_or_init::<DetailsViewOptions>().clone();
    if open.open.is_empty() {
        ui.add_space(24.0);
        ui.vertical_centered(|ui| ui.weak("No physics material is open.\nDouble-click one in Assets, or make one with New > Physics Material there."));
    } else {
        open.shown = open.shown.min(open.open.len() - 1);
        act = strip(ui, &open);
        let one = &mut open.open[open.shown];
        if one.look(root, ui.input(|i| i.time)) {
            said = Some(format!("{} was changed outside the editor, and is shown as it is now", one.path));
        }
        act = bar(ui, one, playing).or(act);
        match document::outside_notice(ui, one.outside.as_ref(), one.gone) {
            Some(OutsideChoice::UseFiles) => act = Some(Act::UseFiles),
            Some(OutsideChoice::KeepMine) => act = Some(Act::KeepMine),
            None => {}
        }
        let before = one.now.clone();
        let mut edited = before.clone();
        let files = Files::default();
        ui.push_id(one.path.as_str(), |ui| {
            details::settings(ui, PANEL, &mut open.search, &mut options, &files, &mut |panel: &mut Panel| {
                settings(panel, &mut edited, &listed);
                false
            })
        });
        let one = &mut open.open[open.shown];
        if edited != before {
            let label = change_label(&before, &edited);
            one.now = edited;
            one.hold(before, label);
        }
        // Once it's let go of.
        let busy = crate::import_settings::is_dragging_in(ui) || crate::import_settings::is_typing_in(ui) || ui.input(|i| i.pointer.any_down());
        if !busy {
            one.finish();
        }
    }
    *materials(world) = open;
    world.get_resource_or_init::<DetailsViewOptions>().set_if_neq(options);
    if let Some(text) = said {
        world.resource_mut::<EditorState>().toasts.info(text);
    }
    if let Some(act) = act {
        run(world, act);
    }
    ask_to_save(ui.ctx(), world);
}

/// What a change from `before` to `after` is called, for Undo: the setting it changed.
pub(crate) fn change_label(before: &PhysicsMaterial, after: &PhysicsMaterial) -> &'static str {
    let changed = [
        (before.friction != after.friction, "Change Friction"),
        (before.friction_combine != after.friction_combine, "Change Friction Combine"),
        (before.bounciness != after.bounciness, "Change Bounciness"),
        (before.bounciness_combine != after.bounciness_combine, "Change Bounciness Combine"),
        (before.surface != after.surface, "Change Surface Type"),
    ];
    match changed.iter().filter(|(changed, _)| *changed).collect::<Vec<_>>()[..] {
        [(_, label)] => label,
        _ => "Change Physics Material",
    }
}

/// The open ones, the shown one lit; unsaved ones have a `*`.
fn strip(ui: &mut egui::Ui, open: &OpenPhysicsMaterials) -> Option<Act> {
    let mut act = None;
    ui.horizontal_wrapped(|ui| {
        for (at, one) in open.open.iter().enumerate() {
            let star = if one.unsaved() { "*" } else { "" };
            let chip = theme::toggle(ui, at == open.shown, format!("{}  {}{star}", ContentKind::PhysicsMaterial.icon(), name(one)), &one.path);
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
fn bar(ui: &mut egui::Ui, one: &Document<PhysicsMaterial>, playing: bool) -> Option<Act> {
    let mut act = None;
    let button = |ui: &mut egui::Ui, enabled: bool, icon: &str, hint: &str, why_not: &str| {
        ui.add_enabled_ui(enabled, |ui| theme::icon_button(ui, icon, hint).on_disabled_hover_text(format!("{hint}\n{why_not}"))).inner.clicked()
    };
    let keys = shortcuts::with_keys(ui.ctx(), "Save", Key::Menu(MenuCommand::SaveLevel));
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
        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
            let about = match playing {
                true => "The game sees changes here as they're made; they stay after Stop.".to_owned(),
                false => format!("Physics material  ·  {}  ·  {}", one.now.surface_type(), one.path),
            };
            ui.add(egui::Label::new(egui::RichText::new(about).size(11.5).color(theme::TEXT_DIM)).truncate());
        });
    });
    act
}

/// Each way of combining two touching things' values, with what it does.
const COMBINES: [(Combine, &str, &str); 4] = [
    (Combine::Average, "Average", "Half of the two together"),
    (Combine::Min, "Min", "The smaller of the two"),
    (Combine::Multiply, "Multiply", "The two times each other"),
    (Combine::Max, "Max", "The larger of the two"),
];

/// What a Combine row is for: how two's are combined, and which counts when they differ.
const COMBINE_HINT: &str = "How the two values of touching things make the one they slide or bounce by. Of two \
                            that combine differently, Max counts over Multiply, Multiply over Min, Min over Average.";

/// A Combine row's dropdown, with a radio button for each.
fn combine_dropdown(ui: &mut egui::Ui, id: &str, value: &mut Combine) {
    let shown = COMBINES.iter().find(|(each, ..)| each == value).map_or("", |(_, name, _)| *name);
    egui::ComboBox::from_id_salt(id).selected_text(shown).width(130.0).show_ui(ui, |ui| {
        for (each, name, hint) in COMBINES {
            if ui.radio(*value == each, name).on_hover_text(hint).clicked() {
                *value = each;
            }
        }
    });
}

/// The Surface Type row's dropdown: Default, then the game's (`listed`), a radio button
/// each; one that isn't of them is shown as it's written.
fn surface_dropdown(ui: &mut egui::Ui, value: &mut String, listed: &SurfaceTypes) {
    let shown = if value.trim().is_empty() { DEFAULT_SURFACE.to_owned() } else { value.clone() };
    egui::ComboBox::from_id_salt("surface type").selected_text(shown).width(160.0).show_ui(ui, |ui| {
        let default = "What has no surface type of the game's. Hits on what's of no physics material say it too";
        if ui.radio(value.trim().is_empty() || value.trim() == DEFAULT_SURFACE, DEFAULT_SURFACE).on_hover_text(default).clicked() {
            value.clear();
        }
        // (Default written in the file by hand isn't shown twice.)
        for each in listed.names.iter().filter(|name| !name.trim().is_empty() && !name.trim().eq_ignore_ascii_case(DEFAULT_SURFACE)) {
            if ui.radio(value.trim() == each.trim(), each.as_str()).clicked() {
                *value = each.trim().to_owned();
            }
        }
        if listed.names.is_empty() {
            ui.label(egui::RichText::new("The game's own are made in\nProject Settings > Physics").small().color(theme::TEXT_DIM));
        }
    });
}

/// Its sections, as Properties' (`details::settings`): Physics and Surface.
fn settings(panel: &mut Panel, material: &mut PhysicsMaterial, listed: &SurfaceTypes) {
    let normal = PhysicsMaterial::default();
    panel.section("Physics", "friction grip slide bounciness bounce restitution combine average min multiply max", |ui, _| {
        details::grid(ui, "physics material physics", |ui| {
            let hint = "How much it grips what slides on it: 0 slides like ice, 1 grips like rubber";
            details::field(ui, "Friction", hint, &mut material.friction, &normal.friction, |ui, v| {
                ui.add(number_field::slider(ui, v, 0.0..=1.5, "").max_decimals(2));
            });
            details::field(ui, "Friction Combine", COMBINE_HINT, &mut material.friction_combine, &normal.friction_combine, |ui, v| {
                combine_dropdown(ui, "friction combine", v);
            });
            let hint = "How much of the speed it's met at comes back: 0 stays down, 1 bounces back as high as it fell";
            details::field(ui, "Bounciness", hint, &mut material.bounciness, &normal.bounciness, |ui, v| {
                ui.add(number_field::slider(ui, v, 0.0..=1.0, "").max_decimals(2));
            });
            details::field(ui, "Bounciness Combine", COMBINE_HINT, &mut material.bounciness_combine, &normal.bounciness_combine, |ui, v| {
                combine_dropdown(ui, "bounciness combine", v);
            });
        });
    });
    panel.section("Surface", "surface type wood metal carpet footsteps hits", |ui, _| {
        details::grid(ui, "physics material surface", |ui| {
            let hint = "What kind of surface it is. Rays, hits and a character's floor tell game code this name, so \
                        footsteps and effects can follow it";
            details::field(ui, "Surface Type", hint, &mut material.surface, &String::new(), |ui, v| surface_dropdown(ui, v, listed));
        });
        if !listed.has(&material.surface) {
            let written = material.surface.trim();
            let near = listed.names.iter().find(|name| name.trim().eq_ignore_ascii_case(written));
            let warning = match near {
                // As written, capitals counting: game code comparing names would miss it.
                Some(near) => format!(
                    "\"{written}\" differs from {} only in capitals, so it isn't one of the game's surface types (Project Settings > Physics). Game code is told it as it's written.",
                    near.trim()
                ),
                None => format!("\"{written}\" isn't one of the game's surface types (Project Settings > Physics). Game code is told it as it's written."),
            };
            document::warn(ui, &warning);
        }
    });
}

fn run(world: &mut World, act: Act) {
    let state = &mut *world.resource_mut::<EditorState>();
    let open = &mut state.data.physics_materials;
    let shown = open.shown;
    let Some(one) = open.open.get_mut(shown) else { return };
    match act {
        Act::Show(at) => {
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
            if let Some(document::Outside::Changed(file)) = one.outside.take() {
                one.use_files(file);
            }
        }
        Act::KeepMine => one.keep_mine(),
        Act::Close(path) => {
            let Some(one) = open.find(&path) else { return };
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
    let Some(path) = materials(world).closing.clone() else { return };
    let Some(answer) = document::ask_to_save(ctx, "unsaved physics material", &shown_name(&path, Some(ContentKind::PhysicsMaterial))) else { return };
    // Why not, if it can't be saved, is a toast.
    let close_it = match answer {
        Answer::Save => save(world, &path),
        Answer::DontSave => true,
        Answer::Cancel => false,
    };
    // Closed without saving while playing: the game has what's saved again.
    let playing = is_playing(world);
    let saved = materials(world).find(&path).filter(|one| close_it && playing && one.played != one.saved).map(|one| one.saved.to_text());
    if let Some(Ok(text)) = saved {
        tell_game(world, &path, &text);
    }
    let open = materials(world);
    if close_it {
        open.close(&path);
    }
    open.closing = None;
}

#[cfg(test)]
#[path = "physics_material_tab_tests.rs"]
mod tests;
