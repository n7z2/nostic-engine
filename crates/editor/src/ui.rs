//! Editor panels (egui). Each panel is its own system, chained so the
//! central viewport is laid out last.

use std::path::{Path, PathBuf};

use bevy::{
    ecs::system::InMut,
    prelude::*,
    window::{PrimaryWindow, WindowCloseRequested},
};
use bevy_egui::{egui, EguiContexts};
use nos_engine::{
    actor::DataRegistry,
    detached_view::{view_detached, ViewDetached},
    game_window::OwnWindow,
    pause::GamePause,
    prelude::*,
    project::ProjectSettings,
    sound::SoundVolumes,
};

use crate::{
    add::add_menu,
    camera::{EditorCamera, EditorCameraPose},
    content::{content_browser, Content, DraggedAsset, Placing},
    detach::{is_simulating, BeforeDetach},
    gizmo::{self, GizmoSettings},
    history::EditorHistory,
    layout::{EditorLayout, EditorTab},
    live_move,
    own_program,
    menu::{self, Menu, MenuContext, MenuParts},
    outliner::Outliner,
    selection::Selection,
    start_here,
    status_bar::{self, StatusBar},
    theme,
    thumbs::Thumbnails,
    toast::{ToastId, Toasts},
    toolbar::{self, EditorMode, Tool, ToolbarChoices},
    viewport::ViewportSettings,
};

/// The status bar's height, in points (the toasts sit above it).
pub const STATUS_BAR_HEIGHT: f32 = 26.0;

/// Entities hidden from the outliner (editor cameras etc.).
#[derive(Component, Default, Clone, Copy)]
pub struct EditorHidden;

#[derive(Resource)]
pub struct ViewportTexture(pub egui::TextureId);

#[derive(Resource, Default)]
pub struct EditorState {
    /// Draw only what the game draws, without the shapes of lights (G).
    pub game_view: bool,
    /// Save a picture of the view next frame (F12, or the viewport's Options).
    pub take_screenshot: bool,
    pub selected: Selection,
    pub viewport_hovered: bool,
    /// The size in screen pixels of where the game's picture is drawn: the whole
    /// viewport, or the game's shape inside it (Preview Game Resolution).
    pub viewport_pixels: UVec2,
    /// The game window's shape to show the picture in, with bars around it
    /// (Options > Preview Game Resolution); `None` fills the viewport.
    pub picture_shape: Option<UVec2>,
    /// A tab to show next frame (Window menu's way: opened where it was, or
    /// brought to the front).
    pub open_tab: Option<EditorTab>,
    pub content: Content,
    /// The data assets open in their tab.
    pub data: crate::data_assets::OpenDataAssets,
    /// The Import Settings tab.
    pub import_settings: crate::import_settings::ImportSettingsTab,
    /// The models open in the Model tab.
    pub models: crate::model_tab::OpenModels,
    /// The textures open in the Texture tab.
    pub textures: crate::texture_tab::OpenTextures,
    /// The sounds open in the Sound tab.
    pub sounds: crate::sound_tab::OpenSounds,
    /// The Animation States files open in their tab.
    pub anim_states: crate::states_tab::OpenStates,
    /// The materials open in the Material tab.
    pub materials: crate::material_tab::OpenMaterials,
    /// The particle systems open in the Particle System tab.
    pub particle_systems: crate::particle_tab::OpenSystems,
    /// The Timeline tab: the sequence open in it (`ActiveSequence`), its keys chosen.
    pub timeline: crate::timeline::Timeline,
    /// Files being imported into `assets/`.
    pub importing: crate::import::Importing,
    /// Notifications in the bottom right corner, as Unreal's toasts (`toast`).
    pub toasts: Toasts,
    /// The toast of Bake Lighting, until the bake reports.
    pub lighting_build: Option<ToastId>,
    /// The toast of Bake Lighting lit per pixel, until its lightmaps are baked.
    pub lightmap_build: Option<ToastId>,
    /// The toast of a clip being baked to the Sequencer, the clip's name and the
    /// animation player it's baked from.
    pub clip_bake: Option<(ToastId, String, Entity)>,
    pub outliner: Outliner,
    pub details_search: String,
    /// An asset to put in the level next frame.
    pub placing: Option<Placing>,
    /// An asset held over the viewport, shown where it would go.
    pub dragged_in: Option<Placing>,
    /// Put the selection on what's below it next frame (End).
    pub drop_to_floor: bool,
    /// Viewport click (render-target pixels) waiting to be ray-cast.
    pub pending_pick: Option<Vec2>,
    /// The viewport's right-click menu, while it's open.
    pub viewport_menu: Option<crate::start_here::ViewportMenu>,
    /// Box dragged in the viewport (render-target pixels).
    pub pending_box: Option<Rect>,
    /// About to open something else or exit.
    pub leaving: Option<Leaving>,
    pub show_save_as: bool,
    pub save_as_name: String,
    /// A menu or popup was shown at the end of the last UI pass (`menu::menus_open`),
    /// or an array's element was being dragged (`array_field::is_dragging`): the
    /// next frame's Esc closes it (or gives up the drag) and isn't a shortcut.
    pub menu_open: bool,
    /// A text field of the editor (the Outliner's search...) had the keys at the
    /// end of the last UI pass: its Esc ends the typing, not Play.
    pub typing: bool,
    /// The top bar's mode.
    pub mode: EditorMode,
    /// An object picker's eyedropper, while it's on (`object_picker`).
    pub object_pick: Option<crate::object_picker::ObjectPick>,
    /// The eyedropper was waiting for a click at the end of the last UI pass:
    /// the next frame's Esc ends it and isn't a shortcut.
    pub eyedropper_on: bool,
    /// The colour picker at the end of the last UI pass: open, whether Esc is
    /// its own, and a command waiting for it to end (`colour_picker::Status`).
    pub colour_picker: crate::colour_picker::Status,
    /// Building the game's C++ (Build C++), its messages, the start-up question.
    pub cpp_build: crate::build_cpp::CppBuilds,
    /// Export > Export Game: the folder being chosen, the export running.
    pub exports: crate::export_game::GameExports,
    /// A section of Project Settings to show next frame (Export > Export Settings...).
    pub project_settings_section: Option<crate::project_settings::Section>,
    /// The Messages tab's page, and what started the last check of the level.
    pub messages: crate::messages_tab::MessagesTab,
    /// Tools > New C++ Class's window, while it's open.
    pub new_cpp_class: Option<crate::cpp_classes::NewClassWindow>,
    /// The component of an object whose settings Properties shows, chosen in its
    /// Components list: the object and the component's name. `None` (or another
    /// object's) shows the object's own.
    pub component: Option<(Entity, String)>,
}

impl EditorState {
    /// The level was changed or clicked: Undo, Delete and the like are its own again, not
    /// those of a tab with steps of its own.
    pub fn level_has_keys(&mut self) {
        self.data.lose_keys();
        self.import_settings.lose_keys();
        self.models.lose_keys();
        self.textures.lose_keys();
        self.sounds.lose_keys();
        self.anim_states.lose_keys();
        self.materials.lose_keys();
        self.particle_systems.lose_keys();
        self.timeline.lose_keys();
    }

    /// An asset's own tab (Model, Texture, Sound, Animation States, Timeline, Data Table, Curve,
    /// Physics Material) has the keys: the level's shortcuts don't act behind it.
    pub fn asset_tab_has_keys(&self) -> bool {
        self.data.tables.has_keys()
            || self.data.curves.has_keys()
            || self.data.physics_materials.has_keys()
            || self.models.with_keys().is_some()
            || self.textures.with_keys().is_some()
            || self.sounds.with_keys().is_some()
            || self.anim_states.with_keys().is_some()
            || self.materials.with_keys().is_some()
            || self.particle_systems.with_keys().is_some()
            || self.timeline.has_keys()
    }

    /// The asset whose import settings Undo and Redo are for, while a tab that shows them
    /// has the keys: Import Settings, Model, Texture or Sound.
    pub fn settings_with_keys(&self) -> Option<&str> {
        self.import_settings.with_keys().or(self.models.with_keys()).or(self.textures.with_keys()).or(self.sounds.with_keys())
    }

    /// What Undo and Redo would do to them then.
    pub fn settings_steps(&self) -> (Option<String>, Option<String>) {
        self.settings_with_keys().map_or_else(default, |path| self.import_settings.steps_of(path))
    }

    /// A tab with undo steps of its own has the keys (Import Settings, Model, Texture,
    /// Sound, Animation States, Timeline; not the Data File tab's, which has its own Save
    /// too): Undo and Redo are its.
    pub fn tab_steps_have_keys(&self) -> bool {
        self.settings_with_keys().is_some()
            || self.anim_states.with_keys().is_some()
            || self.materials.with_keys().is_some()
            || self.particle_systems.with_keys().is_some()
            || self.timeline.has_keys()
    }

    /// What Undo and Redo would do in that tab.
    pub fn tab_steps(&self) -> (Option<String>, Option<String>) {
        match () {
            _ if self.anim_states.with_keys().is_some() => self.anim_states.steps(),
            _ if self.materials.with_keys().is_some() => self.materials.steps(),
            _ if self.particle_systems.with_keys().is_some() => self.particle_systems.steps(),
            _ if self.timeline.has_keys() => self.timeline.steps(),
            _ => self.settings_steps(),
        }
    }
}

/// What happens to the open level next.
#[derive(Clone)]
pub enum Leave {
    New(Box<Level>),
    Open(PathBuf),
    Exit,
}

pub struct Leaving {
    to: Leave,
    /// Frames since it was asked for or since saving started.
    age: u32,
    saving: bool,
}

impl Leaving {
    pub fn new(to: Leave) -> Self {
        Self { to, age: 0, saving: false }
    }

    /// Where it's going.
    #[cfg(test)]
    pub fn to(&self) -> &Leave {
        &self.to
    }
}

/// Opens another level or exits, as soon as nothing unsaved would be lost.
#[allow(clippy::too_many_arguments)]
pub fn leave_level(
    mut state: ResMut<EditorState>,
    mut history: ResMut<EditorHistory>,
    mode: Res<State<EngineMode>>,
    mut next_mode: ResMut<NextState<EngineMode>>,
    mut close: EventReader<WindowCloseRequested>,
    main: Query<(), With<PrimaryWindow>>,
    mut levels: EventWriter<LevelCommand>,
    mut exit: EventWriter<AppExit>,
    mut commands: Commands,
) {
    // (Only the editor's: the X of the game's own window is Stop.)
    if close.read().filter(|event| main.contains(event.window)).count() > 0 && state.leaving.is_none() {
        state.leaving = Some(Leaving::new(Leave::Exit));
    }
    let naming = state.show_save_as;
    let EditorState { leaving, data, .. } = &mut *state;
    let Some(leaving) = leaving else { return };
    if *mode.get() == EngineMode::Playing {
        // Saving now would save where things were pushed to.
        next_mode.set(EngineMode::Editing);
        return;
    }
    if leaving.age == 0 {
        history.look_now = true; // also what's still being typed
        commands.queue(crate::import_settings::keep_typed);
        commands.queue(crate::model_tab::keep_typed);
        commands.queue(crate::texture_tab::keep_typed);
        commands.queue(crate::sound_tab::keep_typed);
        commands.queue(crate::states_tab::keep_typed);
        commands.queue(crate::material_tab::keep_typed);
        commands.queue(crate::particle_tab::keep_typed);
        commands.queue(crate::timeline::keep_typed);
    }
    if !(leaving.saving && naming) {
        leaving.age += 1;
    }
    if leaving.age < 3 {
        return;
    }
    if !unsaved_in_the_way(&leaving.to, &history, data).is_empty() {
        // Saving failed, or no name was chosen: ask again.
        leaving.saving = false;
        return;
    }
    match leaving.to.clone() {
        Leave::New(level) => {
            levels.write(LevelCommand::Replace(*level));
        }
        Leave::Open(path) => {
            levels.write(LevelCommand::Load(path));
        }
        Leave::Exit => {
            exit.write(AppExit::Success);
        }
    }
    state.leaving = None;
    state.selected.clear();
    state.level_has_keys(); // the other level's
}

/// What going `to` there would lose, by name: the level's changes (""), and the open data
/// assets' as the editor closes (they stay open when only the level changes).
fn unsaved_in_the_way(to: &Leave, history: &EditorHistory, data: &crate::data_assets::OpenDataAssets) -> Vec<String> {
    let data = if matches!(to, Leave::Exit) { data.now().unsaved } else { Vec::new() };
    history.unsaved().then(String::new).into_iter().chain(data).collect()
}

/// "Hall, Tape and Key".
fn listed(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => one.clone(),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
    }
}

/// "Save the changes?"
pub fn ui_unsaved(
    mut contexts: EguiContexts,
    mut state: ResMut<EditorState>,
    mut history: ResMut<EditorHistory>,
    current: Res<CurrentLevel>,
    mut levels: EventWriter<LevelCommand>,
) {
    let Some(ctx) = contexts.try_ctx_mut() else { return };
    let asking = |l: &Leaving| l.age >= 3 && !l.saving;
    let Some(leaving) = state.leaving.as_ref().filter(|l| asking(l)) else { return };
    let unsaved = unsaved_in_the_way(&leaving.to, &history, &state.data);
    if unsaved.is_empty() {
        return;
    }
    let mut answer = None;
    let modal = egui::Modal::new("unsaved".into()).show(ctx, |ui| {
        ui.set_width(340.0);
        let level = if current.name.is_empty() { "Untitled" } else { &current.name };
        let names: Vec<String> = unsaved.iter().map(|name| if name.is_empty() { level.to_owned() } else { name.clone() }).collect();
        ui.label(egui::RichText::new(format!("Save the changes to {}?", listed(&names))).font(theme::bold(15.0)));
        ui.add_space(4.0);
        ui.label("They're lost if you don't.");
        if let Some(message) = current.message.as_ref().filter(|m| m.starts_with("Save failed")) {
            ui.colored_label(theme::STOP, message);
        }
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            if theme::tool_button(ui, "Save", theme::ACCENT_FILL, true).clicked() {
                answer = Some(Answer::Save);
            }
            if ui.button("Don't save").clicked() {
                answer = Some(Answer::Discard);
            }
            if ui.button("Cancel").clicked() {
                answer = Some(Answer::Cancel);
            }
        });
    });
    if modal.should_close() {
        answer = Some(Answer::Cancel);
    }
    match answer {
        Some(Answer::Save) => {
            if history.unsaved() {
                levels.write_batch(save_level(&mut state, &current));
            }
            if unsaved.iter().any(|name| !name.is_empty()) {
                for why in state.data.save_all(&assets_root()).1 {
                    state.toasts.fail(why);
                }
            }
            if let Some(leaving) = &mut state.leaving {
                (leaving.age, leaving.saving) = (0, true);
            }
        }
        Some(Answer::Discard) => {
            history.forget_changes();
            if unsaved.iter().any(|name| !name.is_empty()) {
                state.data.forget_changes();
            }
        }
        Some(Answer::Cancel) => state.leaving = None,
        None => {}
    }
}

enum Answer {
    Save,
    Discard,
    Cancel,
}

/// Spawns a level object next frame and selects it; the keys are the level's then.
pub fn place_object(commands: &mut Commands, data: LevelObjectData) {
    commands.queue(move |world: &mut World| {
        let id = spawn_object(world, &data);
        let state = &mut *world.resource_mut::<EditorState>();
        state.selected.set([id]);
        state.level_has_keys();
    });
}

fn last_level_file() -> PathBuf {
    editor_dir().join("last_level")
}

/// The level the editor should open on startup (from the previous session), if it's one
/// of the open project's own.
pub fn last_level() -> Option<PathBuf> {
    last_level_in(&last_level_file(), &assets_root())
}

/// The level `file` notes, if it's there and in `assets` (the open project's): noted from
/// `assets` (`levels/Hall.level.ron`, as Unreal keeps a `/Game/...` map in the project's
/// own config), or as older editors noted it, from the working folder or whole. One
/// outside the project, as a copied project's `.editor` names its original's, is none.
fn last_level_in(file: &Path, assets: &Path) -> Option<PathBuf> {
    let noted = std::fs::read_to_string(file).ok()?;
    let noted = Path::new(noted.trim());
    if noted.as_os_str().is_empty() {
        return None;
    }
    [assets.join(noted), noted.to_path_buf()]
        .into_iter()
        .find(|path| path.is_file() && from_assets(path, assets).is_some())
}

/// `path` from `assets`, in `/`s, if it's in there (both followed to where they really
/// are, so `..` and links can't lead out).
fn from_assets(path: &Path, assets: &Path) -> Option<String> {
    let (path, assets) = match (path.canonicalize(), assets.canonicalize()) {
        (Ok(path), Ok(assets)) => (path, assets),
        _ => (std::path::absolute(path).ok()?, std::path::absolute(assets).ok()?),
    };
    let inside = path.strip_prefix(assets).ok()?;
    let parts: Vec<_> = inside.components().map(|part| part.as_os_str().to_string_lossy()).collect();
    (!parts.is_empty() && !parts.iter().any(|part| part == "..")).then(|| parts.join("/"))
}

/// Notes the level being edited, to open it next time; only while editing: a level game
/// code opens while playing goes at Stop, and the edited one is noted again then.
pub fn remember_last_level(current: Res<CurrentLevel>, mode: Res<State<EngineMode>>) {
    // A hidden run's `--save-level` writes a copy, not the level to go on with.
    if !current.is_changed() || std::env::args().any(|a| a == "--save-level") {
        return;
    }
    remember_level_in(&last_level_file(), &current, *mode.get() == EngineMode::Playing, &assets_root());
}

/// Writes the level's file into `file`, from `assets` (the project's), unless it's playing
/// or the level has no file. One outside `assets` isn't opened next time, so the note of an
/// earlier one goes and the project's start level opens. Whether it wrote.
fn remember_level_in(file: &Path, current: &CurrentLevel, playing: bool, assets: &Path) -> bool {
    let Some(path) = current.path.as_ref().filter(|_| !playing) else { return false };
    let Some(noted) = from_assets(path, assets) else {
        let _ = std::fs::remove_file(file);
        return false;
    };
    if let Some(dir) = file.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    std::fs::write(file, noted.as_bytes()).is_ok()
}

/// File > Save Level (Ctrl+S): what to send to save it to its file, or
/// none when it has none yet and Save Level As asks for a name.
pub fn save_level(state: &mut EditorState, current: &CurrentLevel) -> Option<LevelCommand> {
    match &current.path {
        Some(path) => Some(LevelCommand::Save(path.clone())),
        None => {
            open_save_as(state, current);
            None
        }
    }
}

pub fn open_save_as(state: &mut EditorState, current: &CurrentLevel) {
    state.show_save_as = true;
    state.save_as_name = if current.name.is_empty() {
        "NewLevel".into()
    } else {
        current.name.clone()
    };
}

/// Save Level As closes as Play starts: it would save the level as it's playing.
pub fn close_save_as(mut state: ResMut<EditorState>) {
    state.show_save_as = false;
}

pub fn level_files() -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(assets_root().join("levels"))
        .map(|dir| {
            dir.flatten()
                .map(|e| e.path())
                .filter(|p| {
                    p.to_str()
                        .is_some_and(|s| s.ends_with(&format!(".{LEVEL_EXTENSION}")))
                })
                .collect()
        })
        .unwrap_or_default();
    files.sort();
    files
}

pub fn assets_root() -> PathBuf {
    asset_root()
}

/// The editor's own files for this project (last level, autosave), next to its `assets/`.
pub fn editor_dir() -> PathBuf {
    asset_root().join("../.editor")
}

// ---------------------------------------------------------------------------
// The top bar (menus and buttons), Save Level As, the status bar
// ---------------------------------------------------------------------------

pub fn ui_menu_bar(
    mut contexts: EguiContexts,
    mut state: ResMut<EditorState>,
    mode: Res<State<EngineMode>>,
    current: Res<CurrentLevel>,
    mut levels: EventWriter<LevelCommand>,
    mut commands: Commands,
    pose: Res<EditorCameraPose>,
    history: Res<EditorHistory>,
    mut volumes: ResMut<SoundVolumes>,
    project: Option<Res<ProjectSettings>>,
    classes: Res<ActorRegistry>,
    (mut layout, mut forced_menu, mut forced_tool, mut preferences, pause, detached, before, kept_window): (
        ResMut<EditorLayout>,
        Local<Option<Option<Menu>>>,
        Local<Option<Option<Tool>>>,
        ResMut<crate::preferences::Preferences>,
        Option<Res<GamePause>>,
        Option<Res<ViewDetached>>,
        Option<Res<BeforeDetach>>,
        Res<crate::new_window::KeptWindow>,
    ),
    // The status bar's command line.
    (mut console_view, console_commands, mut console_input): (
        ResMut<crate::console_tab::ConsoleView>,
        Res<nos_engine::console::ConsoleCommands>,
        ResMut<nos_engine::console::ConsoleInput>,
    ),
) {
    let Some(ctx) = contexts.try_ctx_mut() else {
        return; // window closed / not ready
    };
    let playing = *mode.get() == EngineMode::Playing;

    // The top bar (`toolbar`): the menus (`menu`) on its left, the buttons in
    // the middle and on the right. `--top-bar-menu <name>` opens one of its
    // dropdowns, for screenshots.
    let mut now = MenuContext::new(playing, &state, &history, &preferences.shortcuts);
    now.held = pause.is_some_and(|p| p.is_held());
    now.detached = view_detached(detached);
    now.simulating = is_simulating(before);
    now.play_in = preferences.play_in;
    now.window_kept = kept_window.is_kept();
    let mut clicked = None;
    let mut buttons = Vec::new();
    let mut bar_id = None;
    let forced_tool = forced_tool.get_or_insert_with(|| {
        let args = crate::screenshot::args();
        args.iter().position(|a| a == "--top-bar-menu").and_then(|i| args.get(i + 1)).and_then(|n| Tool::named(n))
    });
    let build = project.as_ref().map(|p| p.export.build).unwrap_or_default();
    let mut choices = ToolbarChoices { mode: state.mode, play_in: now.play_in, build };
    // The menus and Create both put commands in: one at a time, never both at once.
    let sound_groups = project.map(|p| p.sound.group_names()).unwrap_or_default();
    let parts = std::cell::RefCell::new(MenuParts { layout: &mut layout, volumes: &mut volumes, sound_groups, commands: &mut commands, open: None, play_in: None });
    let mut menus = |ui: &mut egui::Ui| {
        bar_id = Some(ui.id());
        for menu in Menu::ALL {
            let shown = ui.menu_button(menu.name(), |ui| menu::draw(ui, &menu::entries(menu), &now, &mut parts.borrow_mut()));
            if let Some(Some(command)) = shown.inner {
                clicked = Some(command);
            }
            buttons.push((menu, shown.response));
        }
    };
    let mut quick_add = |ui: &mut egui::Ui| add_menu(ui, &pose, &classes, &mut *parts.borrow_mut().commands);
    let pressed = toolbar::draw(ctx, &now, &mut choices, &mut menus, &mut quick_add, forced_tool.take());
    state.mode = choices.mode;
    let MenuParts { open: opened, play_in, .. } = parts.into_inner();
    if choices.build != build {
        let kind = choices.build;
        commands.queue(move |world: &mut World| crate::export_game::choose_build(world, kind));
    }
    let play_in = play_in.unwrap_or(choices.play_in);
    if play_in != now.play_in {
        preferences.play_in = play_in;
    }
    if let Some(file) = opened {
        state.leaving = Some(Leaving::new(Leave::Open(file)));
    }
    for command in clicked.into_iter().chain(pressed) {
        commands.queue(move |world: &mut World| menu::run(world, command));
    }

    // `--menu <name>` (`--window-menu`: Window): that menu opened as by a click,
    // for screenshots; it closes as usual.
    let wanted = forced_menu.get_or_insert_with(|| {
        let args = crate::screenshot::args();
        let named = args.iter().position(|a| a == "--menu").and_then(|i| args.get(i + 1));
        let window = args.iter().any(|a| a == "--window-menu").then_some(Menu::Window);
        named.and_then(|name| Menu::named(name)).or(window)
    });
    if let (Some(menu), Some(bar)) = (*wanted, bar_id) {
        if let Some((_, button)) = buttons.iter().find(|(m, _)| *m == menu) {
            menu::force_open(ctx, bar, button);
        }
        *wanted = None;
    }

    if state.show_save_as {
        let mut open = true;
        let mut save = false;
        egui::Window::new("Save Level As")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .show(ctx, |ui| {
                ui.label("Name (saved to assets/levels/<name>.level.ron):");
                let edit = ui.text_edit_singleline(&mut state.save_as_name);
                edit.request_focus();
                if edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    save = true;
                }
                if ui.button("Save").clicked() {
                    save = true;
                }
            });
        let name: String = state
            .save_as_name
            .trim()
            .chars()
            .filter(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | ' '))
            .collect();
        if save && !name.is_empty() {
            levels.write(LevelCommand::Save(level_path(&name)));
            state.show_save_as = false;
        } else if !open {
            state.show_save_as = false;
        }
    }

    // The status bar, as Unreal's (`status_bar`); declared before the dock so
    // it sits below it.
    let bar = StatusBar { level: &current.name, unsaved: history.unsaved() };
    let mut console = status_bar::BarConsole { view: &mut console_view, commands: &console_commands, history: console_input.history(), ran: None };
    let clicked = status_bar::draw(ctx, &mut layout, &now, &bar, &mut console);
    if let Some(line) = console.ran.take() {
        console_input.run(&line);
    }
    if let Some(command) = clicked {
        commands.queue(move |world: &mut World| menu::run(world, command));
    }
}

// ---------------------------------------------------------------------------
// Content Browser tab
// ---------------------------------------------------------------------------

pub fn ui_content_browser(
    InMut(ui): InMut<egui::Ui>,
    mut state: ResMut<EditorState>,
    mut commands: Commands,
    mut thumbs: ResMut<Thumbnails>,
    images: Res<Assets<Image>>,
    mode: Res<State<EngineMode>>,
    libraries: Option<Res<nos_engine::actor::cpp::CppGameLibraries>>,
    data: Option<Res<DataRegistry>>,
) {
    let editing = *mode.get() == EngineMode::Editing;
    let classes = crate::cpp_classes::library_classes(libraries.as_deref());
    state.content.data_kinds = data.map(|data| data.0.keys().cloned().collect()).unwrap_or_default();
    content_browser(ui, &mut state, &mut commands, (&mut thumbs, &images), editing, classes);
}

// ---------------------------------------------------------------------------
// Viewport
// ---------------------------------------------------------------------------

/// Where an asset dragged from the Content Browser would land in the viewport
/// drawn by `ui` in `image_rect`: the pointer, if it's over the picture and the
/// viewport itself is what's there (not the Content Drawer, a floating tab or a
/// menu over it, which take their own drops).
fn drop_point(ui: &egui::Ui, image_rect: egui::Rect) -> Option<egui::Pos2> {
    let pos = ui.ctx().pointer_interact_pos()?;
    (image_rect.contains(pos) && ui.ctx().layer_id_at(pos) == Some(ui.layer_id())).then_some(pos)
}

/// The asset let go over the viewport this frame, and where: taken, so
/// nothing else gets it.
fn take_drop(ui: &egui::Ui, image_rect: egui::Rect) -> Option<(String, egui::Pos2)> {
    let pos = drop_point(ui, image_rect)?;
    if !ui.input(|i| i.pointer.any_released()) {
        return None;
    }
    egui::DragAndDrop::take_payload::<DraggedAsset>(ui.ctx()).map(|asset| (asset.path.clone(), pos))
}

#[allow(clippy::too_many_arguments)]
pub fn ui_viewport(
    InMut(ui): InMut<egui::Ui>,
    mut state: ResMut<EditorState>,
    texture: Res<ViewportTexture>,
    target: Res<NosRenderTarget>,
    mode: Res<State<EngineMode>>,
    gizmo_settings: Res<GizmoSettings>,
    viewport: Res<ViewportSettings>,
    mut tool: Local<gizmo::GizmoTool>,
    cameras: Query<(&Camera, &GlobalTransform), With<EditorCamera>>,
    mut commands: Commands,
    globals: Query<&GlobalTransform>,
    parents: Query<&ChildOf>,
    locked: Query<(), With<Locked>>,
    // Where the mouse went down to drag a box.
    mut box_start: Local<Option<egui::Pos2>>,
    mut picture_cursor: ResMut<nos_engine::widget::PictureCursor>,
    (pause, detached, own, windows, before, preferences, keys, mut right_pressed_at, unbaked, components, mut timeline_view): (
        Option<Res<GamePause>>,
        Option<Res<ViewDetached>>,
        Option<Res<OwnWindow>>,
        Query<&Window>,
        Option<Res<BeforeDetach>>,
        Option<Res<crate::preferences::Preferences>>,
        Res<ButtonInput<KeyCode>>,
        // How the camera was as the right button went down over the picture.
        Local<Option<Option<Transform>>>,
        Option<Res<nos_engine::lightmap::UnbakedLighting>>,
        // Objects' components, for the one chosen in Properties.
        Query<(Entity, &nos_engine::level::ObjectComponent)>,
        // What the Timeline shows over the picture: a camera cut's bars and sign, a line.
        Option<ResMut<crate::timeline_view::TimelineView>>,
    ),
    // `stats fps`, `stats times` and the other pages, drawn over the picture.
    (shown_stats, frame_times, stat_numbers): (
        Option<Res<nos_engine::console::ShownStats>>,
        Option<Res<nos_engine::frame_timing::FrameTimes>>,
        Option<Res<nos_engine::console::StatNumbers>>,
    ),
) {
    let editing = *mode.get() == EngineMode::Editing;
    let detached = !editing && view_detached(detached);
    egui::CentralPanel::default()
        .frame(egui::Frame::default().fill(theme::BG_DARKEST))
        .show_inside(ui, |ui| {
            let (rect, _response) = ui.allocate_exact_size(ui.available_size(), egui::Sense::click_and_drag());
            // The picture fills the viewport, drawn at its size in real pixels
            // (as Unreal's), so it's sharp; `viewport::fit_picture` sizes it.
            // Previewing the game, it has the game window's shape, bars around.
            let ppp = ui.ctx().pixels_per_point();
            let pixels = (rect.size() * ppp).round();
            let (offset, size) = match state.picture_shape {
                Some(shape) => crate::viewport::letterbox(Vec2::new(pixels.x, pixels.y), shape),
                None => (Vec2::ZERO, Vec2::new(pixels.x, pixels.y)),
            };
            let image_rect = egui::Rect::from_min_size(
                rect.min + egui::vec2(offset.x, offset.y) / ppp,
                egui::vec2(size.x, size.y) / ppp,
            );
            // For the colour picker's eyedropper.
            ui.ctx().data_mut(|d| d.insert_temp(crate::colour_picker::viewport_key(), image_rect));
            let wanted = size.as_uvec2();
            if state.viewport_pixels != wanted {
                state.viewport_pixels = wanted;
            }
            if image_rect != rect {
                // Black, as Unreal's aspect ratio bars.
                ui.painter().rect_filled(rect, 0.0, egui::Color32::BLACK);
            }
            ui.painter().image(
                texture.0,
                image_rect,
                egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                egui::Color32::WHITE,
            );
            // `stats fps` (Options > Show FPS), `stats times` and the other pages.
            let stats_at = shown_stats
                .as_deref()
                .and_then(|shown| crate::console_tab::draw_stats(ui, image_rect, shown, frame_times.as_deref(), stat_numbers.as_deref()));
            // Each below the one before, where it would cover it.
            let mut signs: Vec<egui::Rect> = stats_at.into_iter().collect();
            if let Some(pause) = pause.as_deref().filter(|_| !editing) {
                signs.extend(crate::play_pause::pause_sign(ui, image_rect, &signs, pause));
            }
            let unbaked_at = unbaked.as_deref().filter(|_| editing && !state.game_view).and_then(|unbaked| crate::play_pause::unbaked_sign(ui, image_rect, unbaked));
            // The Timeline's camera cut and line (only while editing), and its x back to the viewport's own view.
            let cut_back = timeline_view.as_deref().filter(|_| editing).and_then(|view| crate::timeline_view::overlay(ui, image_rect, view, unbaked_at.as_slice()));
            if detached {
                let keymap = preferences.as_ref().map(|p| p.shortcuts.clone()).unwrap_or_default();
                crate::detach::detached_sign(ui, image_rect, &signs, &keymap, is_simulating(before));
            } else if own.is_some() {
                let keymap = preferences.as_ref().map(|p| p.shortcuts.clone()).unwrap_or_default();
                crate::new_window::window_sign(ui, image_rect, &signs, &keymap);
            }
            // Hover / click are read from raw pointer state rather than the
            // egui response: the gizmo places its own widget under the cursor,
            // which would otherwise steal hover and clicks from the viewport.
            // (egui isn't told that the mouse went to the game's own window.)
            let in_games = own.as_ref().and_then(|own| windows.get(own.window()).ok()).is_some_and(|w| w.cursor_position().is_some());
            let pointer = ui.input(|i| i.pointer.hover_pos()).filter(|_| !in_games);
            let over_viewport = pointer.is_some_and(|p| {
                rect.contains(p) && ui.ctx().layer_id_at(p) == Some(ui.layer_id())
            });
            state.viewport_hovered = over_viewport;
            let (pressed, down, released) =
                ui.input(|i| (i.pointer.primary_pressed(), i.pointer.primary_down(), i.pointer.primary_released()));

            let on_target = |pos: egui::Pos2| {
                let uv = (pos - image_rect.min) / image_rect.size();
                Vec2::new(uv.x * target.size.x as f32, uv.y * target.size.y as f32)
            };
            // While playing, the screen's widgets answer the mouse, in the
            // screen's own pixels (not the 3D picture's, at its render scale).
            let screen = target.screen_size().as_vec2();
            let on_screen = |pos: egui::Pos2| {
                let uv = (pos - image_rect.min) / image_rect.size();
                Vec2::new(uv.x, uv.y) * screen
            };
            let on_picture = pointer.filter(|p| over_viewport && image_rect.contains(*p)).map(on_screen);
            picture_cursor.set_if_neq(nos_engine::widget::PictureCursor::At(on_picture.filter(|_| !editing && !detached)));

            // Detached from the player, what's playing can be picked.
            if !editing {
                state.viewport_menu = None;
            }
            if !editing && !detached {
                *box_start = None;
                tool.end_drag(); // (What was held is let go of as the view goes back.)
                return;
            }
            // Something from the Content Browser.
            if egui::DragAndDrop::has_payload_of_type::<DraggedAsset>(ui.ctx()) {
                if detached {
                    *box_start = None;
                    return; // a playing level takes no new objects
                }
                if let Some(pos) = drop_point(ui, image_rect) {
                    theme::drop_mark(ui, image_rect);
                    if let Some(asset) = egui::DragAndDrop::payload::<DraggedAsset>(ui.ctx()) {
                        let (path, pixel) = (asset.path.clone(), Some(on_target(pos)));
                        state.dragged_in = Some(Placing { path, pixel, animated: false });
                    }
                }
                if let Some((path, pos)) = take_drop(ui, image_rect) {
                    let pixel = Some(on_target(pos));
                    state.placing = Some(Placing { path, pixel, animated: false });
                }
                return;
            }

            // The colour picker's eyedropper: a click is its (it reads the
            // pixel), not a selection or a box.
            if crate::colour_picker::dropper_on(ui.ctx()) {
                *box_start = None;
                return;
            }

            // An object picker's eyedropper: a click picks what's under the
            // mouse (`process_viewport_pick`), no gizmo, no box.
            if crate::object_picker::ObjectPick::waiting(&state.object_pick) {
                *box_start = None;
                let over = pointer.filter(|p| over_viewport && image_rect.contains(*p));
                if let Some(pick) = state.object_pick.as_mut() {
                    pick.pointer = over.map(on_target);
                    if over.is_none() {
                        pick.hovered = None;
                    }
                }
                if let (Some(at), Some(pick)) = (over, state.object_pick.as_ref()) {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
                    crate::object_picker::viewport_hint(ui, pick, at);
                    if pressed {
                        state.pending_pick = Some(on_target(at));
                    }
                }
                return;
            }

            // The right-click menu.
            if editing {
                if let Some(place) = start_here::show_menu(ui.ctx(), &mut state.viewport_menu) {
                    commands.queue(move |world: &mut World| own_program::play(world, Some(place)));
                }
                let over = pointer.filter(|p| over_viewport && image_rect.contains(*p));
                let camera = cameras.single().ok().filter(|_| !viewport.view.is_ortho()).map(|(_, at)| at.compute_transform());
                let per_pixel = preferences.as_ref().map(|p| p.camera.clone()).unwrap_or_default().look_per_pixel();
                let clicked = start_here::right_clicked(ui, over.is_some(), camera, per_pixel, &mut right_pressed_at);
                let with_key = start_here::menu_key(&keys) && !ui.ctx().wants_keyboard_input();
                if let Some(at) = over.filter(|_| clicked || with_key) {
                    let pixel = on_target(at);
                    commands.queue(move |world: &mut World| start_here::open_menu(world, at, pixel, with_key));
                }
            }

            // Transform gizmo for the selection, also on what's playing.
            let mut over_gizmo = false;
            if let Ok(camera) = cameras.single() {
                let objects = gizmo::moved_by_gizmo(&state.selected, state.component.as_ref(), &locked, &parents, &components);
                let ui = ui.new_child(egui::UiBuilder::new().max_rect(image_rect));
                let dragged = gizmo::viewport_gizmo(
                    &ui,
                    &mut tool,
                    &gizmo_settings,
                    &viewport.snapping,
                    image_rect,
                    camera,
                    &objects,
                    &globals,
                    &parents,
                );
                over_gizmo = dragged.over;
                if dragged.ended || !dragged.moves.is_empty() {
                    commands.queue(move |world: &mut World| {
                        if dragged.ended {
                            live_move::let_go(world);
                        }
                        dragged.moves.into_iter().for_each(|(object, to)| live_move::put(world, object, to));
                    });
                }
            }

            // Click to select, or drag a box (queued, resolved by
            // `process_viewport_pick` and `process_viewport_box`).
            let on_cut_back = pointer.is_some_and(|p| over_viewport && cut_back.is_some_and(|back| back.contains(p)));
            if pressed && on_cut_back {
                if let Some(view) = timeline_view.as_mut() {
                    view.look_through = false;
                }
            }
            if pressed {
                let start = pointer.filter(|p| over_viewport && !over_gizmo && !on_cut_back && image_rect.contains(*p));
                *box_start = start;
            }
            if !down && !released {
                // Let go of where the editor isn't told, as another program got the
                // keys (`live_move`): no click and no box.
                *box_start = None;
            }
            let (Some(start), Some(now)) = (*box_start, ui.ctx().pointer_latest_pos()) else { return };
            let now = now.clamp(image_rect.min, image_rect.max);
            let is_box = start.distance(now) > 6.0;
            if down {
                if is_box {
                    let area = egui::Rect::from_two_pos(start, now);
                    let stroke = egui::Stroke::new(1.0_f32, theme::ACCENT);
                    ui.painter().rect_filled(area, 0.0, theme::ACCENT.gamma_multiply(0.12));
                    ui.painter().rect_stroke(area, 0.0, stroke, egui::StrokeKind::Inside);
                }
                return;
            }
            *box_start = None;
            if is_box {
                state.pending_box = Some(Rect::from_corners(on_target(start), on_target(now)));
            } else {
                state.pending_pick = Some(on_target(start));
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder of this test's own, empty, next to the test program (so on the working
    /// folder's drive), with projects `games` in it, each with two levels in its
    /// `assets/levels/`: the folder, and each one's `assets/` and `.editor/last_level`.
    fn projects<const N: usize>(test: &str, games: [&str; N]) -> (PathBuf, [(PathBuf, PathBuf); N]) {
        let exe = std::env::current_exe().unwrap();
        let dir = exe.parent().unwrap().join(format!("nos_editor_last_level_{test}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let made = games.map(|game| {
            let assets = dir.join(game).join("assets");
            std::fs::create_dir_all(assets.join("levels")).unwrap();
            for name in ["MainMenu", "Hall"] {
                std::fs::write(assets.join(format!("levels/{name}.level.ron")), "()").unwrap();
            }
            (assets, dir.join(game).join(".editor/last_level"))
        });
        (dir, made)
    }

    fn level(path: PathBuf) -> CurrentLevel {
        CurrentLevel { path: Some(path), ..default() }
    }

    /// The level opened while playing isn't the one to open next time: the edited one is,
    /// noted again as Stop brings it back.
    #[test]
    fn the_last_level_is_the_edited_one_not_one_opened_in_play() {
        let (dir, [(assets, file)]) = projects("play", ["game"]);
        assert!(remember_level_in(&file, &level(assets.join("levels/MainMenu.level.ron")), false, &assets));
        assert!(!remember_level_in(&file, &level(assets.join("levels/Hall.level.ron")), true, &assets), "opened by game code in Play");
        assert!(!remember_level_in(&file, &CurrentLevel::default(), false, &assets), "no file yet");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "levels/MainMenu.level.ron");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Noted from the project's `assets/`, and opened from there again; a level
    /// outside the project isn't noted, and the note of the one before goes.
    #[test]
    fn the_last_level_is_noted_from_the_projects_assets_and_found_again() {
        let (dir, [(assets, file), (other, _)]) = projects("round-trip", ["game", "other"]);
        let hall = assets.join("levels/Hall.level.ron");
        assert!(remember_level_in(&file, &level(hall.clone()), false, &assets));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "levels/Hall.level.ron");
        assert_eq!(last_level_in(&file, &assets), Some(hall));
        // However the project was named when opened: a path with `..` in it is the same level.
        let roundabout = assets.join("levels/../levels/MainMenu.level.ron");
        assert!(remember_level_in(&file, &level(roundabout), false, &assets));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "levels/MainMenu.level.ron");
        assert!(!remember_level_in(&file, &level(other.join("levels/Hall.level.ron")), false, &assets));
        assert!(!file.exists() && last_level_in(&file, &assets).is_none());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// `path` from the working folder, as older editors noted a level opened by `--project`
    /// given from there.
    fn from_working_folder(path: &Path) -> PathBuf {
        let (path, here) = (path.canonicalize().unwrap(), std::env::current_dir().unwrap().canonicalize().unwrap());
        let shared = path.components().zip(here.components()).take_while(|(a, b)| a == b).count();
        assert!(shared > 0, "{} and the working folder {} on one drive", path.display(), here.display());
        let up = here.components().skip(shared).map(|_| std::path::Component::ParentDir);
        up.chain(path.components().skip(shared)).collect()
    }

    /// A copied project (its `.editor` copied too) whose note names the original's level
    /// opens none of the original's, so the start level opens instead. A level in the open
    /// project as older editors noted it, from the working folder or whole, still opens.
    #[test]
    fn a_last_level_outside_the_project_isnt_opened() {
        let (dir, [(original, _), (copy, file)]) = projects("copied", ["original", "copy"]);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        let theirs = original.join("levels/Hall.level.ron");
        let notes = [
            theirs.clone(),
            from_working_folder(&theirs),
            copy.join("../../original/assets/levels/Hall.level.ron"),
            PathBuf::from("../../original/assets/levels/Hall.level.ron"),
            PathBuf::from("levels/Nowhere.level.ron"),
            PathBuf::new(),
        ];
        for noted in notes {
            std::fs::write(&file, noted.to_string_lossy().as_bytes()).unwrap();
            assert_eq!(last_level_in(&file, &copy), None, "{}", noted.display());
        }
        let ours = copy.join("levels/Hall.level.ron");
        for noted in [ours.clone(), from_working_folder(&ours)] {
            std::fs::write(&file, noted.to_string_lossy().as_bytes()).unwrap();
            assert_eq!(last_level_in(&file, &copy), Some(noted.clone()), "an older editor's note, in the project: {}", noted.display());
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn save_level_as_closes_as_play_starts() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, bevy::state::app::StatesPlugin))
            .insert_state(EngineMode::Editing)
            .init_resource::<EditorState>()
            .add_systems(OnEnter(EngineMode::Playing), close_save_as);
        open_save_as(&mut app.world_mut().resource_mut::<EditorState>(), &CurrentLevel::default());
        app.update();
        assert!(app.world().resource::<EditorState>().show_save_as);
        app.world_mut().resource_mut::<NextState<EngineMode>>().set(EngineMode::Playing);
        app.update();
        assert!(!app.world().resource::<EditorState>().show_save_as);
    }

    /// A viewport filling the window, the Content Drawer over its bottom half
    /// with a folder tile that takes dropped assets; an asset dragged from it
    /// and let go over the drawer, then over the viewport.
    #[test]
    fn an_asset_dropped_on_the_drawer_goes_to_its_folder_not_into_the_level() {
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let drawer = egui::Rect::from_min_max(egui::pos2(0.0, 300.0), egui::pos2(800.0, 600.0));
        let mut time = 0.0;
        // What the viewport placed, and what the folder tile got.
        let mut frame = |events: Vec<egui::Event>, drag: bool| {
            time += 0.02;
            let input = egui::RawInput { screen_rect: Some(screen), time: Some(time), events, ..Default::default() };
            let (mut placed, mut moved) = (None, None);
            let _ = ctx.run(input, |ctx| {
                if drag {
                    egui::DragAndDrop::set_payload(ctx, DraggedAsset { path: "Meshes/sofa.glb".into(), what: "Model".into() });
                }
                egui::CentralPanel::default().show(ctx, |ui| placed = take_drop(ui, ui.max_rect()));
                egui::Area::new("drawer".into())
                    .order(egui::Order::Middle)
                    .fixed_pos(drawer.min)
                    .show(ctx, |ui| {
                        ui.set_min_size(drawer.size());
                        let tile = ui.allocate_rect(drawer, egui::Sense::hover());
                        moved = tile.dnd_release_payload::<DraggedAsset>().map(|a| a.path.clone());
                    });
            });
            (placed, moved)
        };
        let at = |x: f32, y: f32| egui::pos2(x, y);
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let over_drawer = at(400.0, 450.0);
        frame(vec![], false);
        frame(vec![egui::Event::PointerMoved(over_drawer), button(over_drawer, true)], true);
        frame(vec![egui::Event::PointerMoved(over_drawer + egui::vec2(5.0, 0.0))], false);
        let (placed, moved) = frame(vec![button(over_drawer, false)], false);
        assert_eq!(placed, None, "nothing placed in the level");
        assert_eq!(moved.as_deref(), Some("Meshes/sofa.glb"), "the folder got it");

        // Over the viewport, it's placed.
        let over_viewport = at(400.0, 150.0);
        frame(vec![egui::Event::PointerMoved(over_viewport), button(over_viewport, true)], true);
        frame(vec![egui::Event::PointerMoved(over_viewport + egui::vec2(5.0, 0.0))], false);
        let (placed, moved) = frame(vec![button(over_viewport, false)], false);
        assert_eq!(placed.map(|(path, _)| path).as_deref(), Some("Meshes/sofa.glb"));
        assert_eq!(moved, None);
    }
}
