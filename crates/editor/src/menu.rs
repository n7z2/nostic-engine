//! The menu bar, as Unreal 5.8's level editor: File, Edit, Window, Tools,
//! Build, Select, Actor, Help, with section names in grey capitals and each
//! line's shortcut at its right. Only what this editor can do is listed (what
//! Unreal has and we don't yet: [EDITOR.md](../../../docs/roadmap/EDITOR.md) 1).
//!
//! Every line runs a [`MenuCommand`], and the shortcut it shows is the one that
//! runs the same command from the keyboard ([`menu_shortcuts`]): both the
//! person's keys (Preferences > Shortcuts, `shortcuts`), so the two can't drift
//! apart. The main toolbar's buttons run the same commands (`toolbar`), as
//! Unreal's menus and toolbars share its UI commands.

use std::path::PathBuf;

use bevy::prelude::*;
use bevy_egui::{egui, EguiContexts};
use nos_engine::{actor::cpp::CppHotReload, detached_view::{view_detached, ViewDetached}, prelude::*, sound::SoundVolumes};

use crate::{
    data_assets::{self, DataNow},
    history::{EditorHistory, HistoryRequest},
    layout::{window_menu, EditorLayout, EditorTab},
    own_program::{self, PlayIn},
    preferences::Preferences,
    selection,
    shortcuts::{Chord, Command, Keymap},
    sound_ui::volume_menu,
    theme::{self, icons},
    ui::{level_files, open_save_as, save_level, EditorState, Leave, Leaving},
};

/// The menus of the bar, in Unreal's order, with our names (rule 15).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Menu {
    File,
    Edit,
    Window,
    Tools,
    Build,
    Select,
    /// What the selected objects can do (Unreal's Actor menu).
    Object,
    Help,
}

impl Menu {
    pub const ALL: [Self; 8] =
        [Self::File, Self::Edit, Self::Window, Self::Tools, Self::Build, Self::Select, Self::Object, Self::Help];

    pub fn name(self) -> &'static str {
        match self {
            Self::File => "File",
            Self::Edit => "Edit",
            Self::Window => "Window",
            Self::Tools => "Tools",
            Self::Build => "Build",
            Self::Select => "Select",
            Self::Object => "Object",
            Self::Help => "Help",
        }
    }

    /// `--menu file`: a menu by its name, any case.
    pub fn named(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|m| m.name().eq_ignore_ascii_case(name))
    }
}

/// What a new level starts from (Unreal's New Level dialog: Empty Level, Basic...).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Template {
    Empty,
    Demo,
}

/// Everything a line of the menu bar, a button of the main toolbar, or their
/// shortcut does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MenuCommand {
    NewLevel(Template),
    SaveLevel,
    SaveLevelAs,
    /// The data file shown in its tab (`data_assets`); while the tab has the keys,
    /// Save Level's run it.
    SaveData,
    /// The level and every open data file with unsaved changes (Unreal: Save All).
    SaveAll,
    Exit,
    Undo,
    Redo,
    Duplicate,
    Delete,
    BakeLighting,
    /// Build > Check Level: the level checked for problems, shown in Messages
    /// (Unreal: Build > Map Check).
    CheckLevel,
    SelectAll,
    DeselectAll,
    InvertSelection,
    Rename,
    HideSelected,
    ShowAll,
    DropToFloor,
    /// The toolbar's Play (Alt+P): play where its options say (`own_program`).
    Play,
    /// Play without a player: the game goes on, the editor's camera stays (Alt+S;
    /// Unreal: Simulate).
    Simulate,
    /// The toolbar's Stop while playing (Esc).
    Stop,
    /// Holds the game still while playing, or lets it go on: Pause, and Resume
    /// in its place while it's held (the Pause key).
    Pause,
    /// Lets one frame of the held game go by.
    Step,
    /// The view off the player while playing, the editor's own camera flying
    /// through the game (Unreal: Eject), and Back to Player in its place while it
    /// is (Unreal: Possess); while simulating, Control Player; F8.
    Detach,
    /// What's selected stays as it is now when play stops (K; Unreal: Keep
    /// Simulation Changes; `keep`).
    KeepChanges,
    /// Play's options: the game's own window opens at the project's size again, where
    /// it was first (`new_window`).
    ResetGameWindow,
    /// Edit > Project Settings: opens its window.
    ProjectSettings,
    /// Edit > Preferences: opens the person's own settings for the editor.
    Preferences,
    /// Build > Hot Reload: the game's C++ loaded again as it's built
    /// (Unreal's Live Coding without its compile; while playing, when play stops).
    HotReload,
    /// Build > Build C++ and the top bar's Build (Ctrl+Alt+F11): the game's
    /// C++ built in the background, then Hot Reload (Unreal's Compile button,
    /// Live Coding's compile).
    BuildCpp,
    /// Build > Cancel Build: stops the build running.
    CancelBuild,
    /// Tools > New C++ Class: a class's `.h` and `.cpp` made from a parent
    /// class, then built (Unreal's New C++ Class wizard).
    NewCppClass,
    /// Tools > Open C++ Project: the game's C++ folder in Visual Studio or VS
    /// Code (Unreal's Open Visual Studio).
    OpenCppProject,
    /// The top bar's Export > Export Game: the game made into a folder to hand
    /// out, without the editor (Unreal's Platforms > Package Project; `export_game`).
    ExportGame,
    /// Export > Export Settings...: Project Settings at its Export section
    /// (Unreal's Platforms > Packaging Settings...).
    ExportSettings,
}

impl MenuCommand {
    /// Every command, for the shortcuts.
    pub const ALL: [Self; 37] = [
        Self::NewLevel(Template::Empty),
        Self::NewLevel(Template::Demo),
        Self::SaveLevel,
        Self::SaveLevelAs,
        Self::SaveData,
        Self::SaveAll,
        Self::Exit,
        Self::Undo,
        Self::Redo,
        Self::Duplicate,
        Self::Delete,
        Self::BakeLighting,
        Self::CheckLevel,
        Self::SelectAll,
        Self::DeselectAll,
        Self::InvertSelection,
        Self::Rename,
        Self::HideSelected,
        Self::ShowAll,
        Self::DropToFloor,
        Self::Play,
        Self::Simulate,
        Self::Stop,
        Self::Pause,
        Self::Step,
        Self::Detach,
        Self::KeepChanges,
        Self::ResetGameWindow,
        Self::ProjectSettings,
        Self::Preferences,
        Self::HotReload,
        Self::BuildCpp,
        Self::CancelBuild,
        Self::NewCppClass,
        Self::OpenCppProject,
        Self::ExportGame,
        Self::ExportSettings,
    ];

    /// Its words in the menu (Unreal's lines, in our own words: rule 15).
    pub fn label(self) -> &'static str {
        match self {
            Self::NewLevel(Template::Empty) => "Empty Level",
            Self::NewLevel(Template::Demo) => "Demo Level",
            Self::SaveLevel => "Save Level",
            Self::SaveLevelAs => "Save Level As...",
            Self::SaveData => "Save Data File",
            Self::SaveAll => "Save All",
            Self::Exit => "Exit",
            Self::Undo => "Undo",
            Self::Redo => "Redo",
            Self::Duplicate => "Duplicate",
            Self::Delete => "Delete",
            Self::BakeLighting => "Bake Lighting",
            Self::CheckLevel => "Check Level",
            Self::SelectAll => "Select All",
            Self::DeselectAll => "Deselect All",
            Self::InvertSelection => "Invert Selection",
            Self::Rename => "Rename",
            Self::HideSelected => "Hide Selected",
            Self::ShowAll => "Show All",
            Self::DropToFloor => "Drop to Floor",
            Self::Play => "Play",
            Self::Simulate => "Simulate",
            Self::Stop => "Stop",
            Self::Pause => "Pause",
            Self::Step => "Step",
            Self::Detach => "Detach",
            Self::KeepChanges => "Keep Changes",
            Self::ResetGameWindow => "Reset Window Size and Place",
            Self::ProjectSettings => "Project Settings...",
            Self::Preferences => "Preferences...",
            Self::HotReload => "Hot Reload",
            Self::BuildCpp => "Build C++",
            Self::CancelBuild => "Cancel Build",
            Self::NewCppClass => "New C++ Class...",
            Self::OpenCppProject => "Open C++ Project",
            Self::ExportGame => "Export Game...",
            Self::ExportSettings => "Export Settings...",
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Self::NewLevel(_) => icons::FILE_PLUS,
            Self::SaveLevel => icons::FLOPPY_DISK,
            Self::SaveLevelAs | Self::SaveData => "",
            Self::SaveAll => icons::FLOPPY_DISK_BACK,
            Self::Exit => icons::SIGN_OUT,
            Self::Undo => icons::ARROW_U_UP_LEFT,
            Self::Redo => icons::ARROW_U_UP_RIGHT,
            Self::Duplicate => icons::COPY,
            Self::Delete => icons::TRASH,
            Self::BakeLighting => icons::LIGHTBULB,
            Self::CheckLevel => icons::CHECK_CIRCLE,
            Self::SelectAll => icons::SELECTION_ALL,
            Self::DeselectAll => icons::SELECTION_SLASH,
            Self::InvertSelection => icons::SELECTION_INVERSE,
            Self::Rename => icons::PENCIL_SIMPLE,
            Self::HideSelected => icons::EYE_SLASH,
            Self::ShowAll => icons::EYE,
            Self::DropToFloor => icons::ARROW_LINE_DOWN,
            Self::Play => icons::PLAY,
            Self::Simulate => icons::FLASK,
            Self::Stop => icons::STOP,
            Self::Pause => icons::PAUSE,
            Self::Step => icons::SKIP_FORWARD,
            Self::Detach => icons::DRONE,
            Self::KeepChanges => icons::BOOKMARK_SIMPLE,
            Self::ResetGameWindow => icons::ARROW_COUNTER_CLOCKWISE,
            Self::ProjectSettings => icons::GEAR_SIX,
            Self::Preferences => icons::USER_GEAR,
            Self::HotReload => icons::ARROWS_CLOCKWISE,
            Self::BuildCpp => icons::HAMMER,
            Self::CancelBuild => icons::X_SQUARE,
            Self::NewCppClass => icons::FILE_PLUS,
            Self::OpenCppProject => icons::CODE,
            Self::ExportGame => icons::PACKAGE,
            Self::ExportSettings => icons::GEAR_SIX,
        }
    }

    /// Its words and icon as things are now: Play says where if it isn't the
    /// viewport, Pause is Resume while the game is held, and Detach is Back to
    /// Player while detached (Control Player while simulating: they haven't been
    /// controlled yet); the others are as ever.
    pub fn shown(self, now: &MenuContext) -> (&'static str, &'static str) {
        match self {
            Self::Play if now.play_in == PlayIn::NewWindow => ("Play In a New Window", icons::PLAY),
            Self::Play if now.play_in == PlayIn::OwnProgram => ("Play In Its Own Program", icons::PLAY),
            Self::Pause if now.held => ("Resume", icons::PLAY),
            Self::Detach if now.simulating => ("Control Player", icons::PERSON_SIMPLE_WALK),
            Self::Detach if now.detached => ("Back to Player", icons::PERSON_SIMPLE_WALK),
            _ => (self.label(), self.icon()),
        }
    }

    /// Works on the selection or what can be selected (the Content Browser's
    /// selection has its own keys).
    pub fn acts_on_selection(self) -> bool {
        use MenuCommand::*;
        matches!(
            self,
            Duplicate | Delete | Rename | HideSelected | ShowAll | DropToFloor | SelectAll | DeselectAll | InvertSelection | KeepChanges
        )
    }

    /// Its shortcut as the menu shows it (the person's, Preferences > Shortcuts), or "".
    pub fn shortcut_text(self, keymap: &Keymap) -> String {
        keymap.text(Command::Menu(self))
    }

    /// The keys that run it as things are now, as [`shortcut_command`] reads them.
    pub fn chords_now(self, now: &MenuContext) -> Vec<Chord> {
        let mut chords = now.keymap.chords(Command::Menu(self));
        if self == Self::SaveData && now.data.keys {
            chords.extend(now.keymap.chords(Command::Menu(Self::SaveLevel)));
        }
        chords
    }

    /// Its shortcut as things are now: Save Level's is Save Data File's while its
    /// tab has the keys.
    pub fn keys_now(self, now: &MenuContext) -> String {
        match self {
            Self::SaveLevel if now.data.keys => String::new(),
            Self::SaveData if now.data.keys => Self::SaveLevel.shortcut_text(&now.keymap),
            _ => self.shortcut_text(&now.keymap),
        }
    }

    /// A toolbar button's tooltip, as Unreal's: its name and shortcut, e.g.
    /// "Save Level (Ctrl+S)"; if it can't run now, why.
    pub fn tooltip(self, now: &MenuContext) -> String {
        let keys = self.keys_now(now);
        let (label, _) = self.shown(now);
        let name = if keys.is_empty() { label.to_owned() } else { format!("{label} ({keys})") };
        match self.why_not(now) {
            Some(why) => format!("{name}\n{why}"),
            None => name,
        }
    }

    /// Whether it can run now; if not, why (said when the greyed line is hovered).
    pub fn why_not(self, now: &MenuContext) -> Option<&'static str> {
        use MenuCommand::*;
        let editing = "Not while playing";
        match self {
            // The Model tab has the keys: never for what's selected in the level behind it.
            Duplicate | Delete | Rename if now.point.is_some() => None,
            Duplicate | Delete | Rename | HideSelected | DropToFloor if now.model_keys => Some("Choose a point or an event in the Model tab, or click in the level first"),
            KeepChanges if now.playing && now.model_keys => Some("Click in the level first"),
            // Nor behind the Texture or Sound tab, which have nothing of their own for them.
            // The Timeline's Delete is its own (keys, or a track).
            Delete if now.timeline_keys || now.curve_keys => None,
            Duplicate | Rename | HideSelected | DropToFloor if now.timeline_keys => Some("Click in the level first"),
            KeepChanges if now.playing && now.timeline_keys => Some("Click in the level first"),
            // The Particle System tab's are for its chosen emitter, the Data Table tab's for
            // its chosen row.
            Duplicate | Delete | Rename if now.emitter_keys || now.row_keys => None,
            Duplicate | Delete | Rename | HideSelected | DropToFloor if now.picture_or_sound_keys => Some("Click in the level first"),
            KeepChanges if now.playing && now.picture_or_sound_keys => Some("Click in the level first"),
            Play | Simulate if now.playing => Some("Already playing"),
            Stop | Pause | Step | Detach | KeepChanges if !now.playing => Some("Not playing"),
            Step if !now.held => Some("Pause first: it then goes on a frame at a time"),
            BuildCpp if now.building => Some("Already building: Build > Cancel Build stops it"),
            BuildCpp if !now.can_build => Some("The project has no C++ to build (no CMakeLists.txt in its folder)"),
            CancelBuild if !now.building => Some("Nothing is being built"),
            ExportGame if now.exporting => Some("Already exporting the game"),
            NewCppClass | OpenCppProject if !now.can_build => Some("The project has no C++ yet (no CMakeLists.txt in its folder)"),
            // Project Settings and Preferences can change while playing, as in
            // Unreal; Hot Reload is asked then, and done when play stops; a
            // build runs while playing, as Unreal's, and reloads at Stop; so
            // a new class can be made then too.
            // Export Game exports the files as saved, so it runs while playing too.
            NewLevel(_) | Exit | Play | Simulate | Stop | Pause | Step | Detach | ProjectSettings | Preferences | HotReload | BuildCpp | CancelBuild | NewCppClass
            | OpenCppProject | ExportGame | ExportSettings => None,
            KeepChanges => (now.selected == 0).then_some("Nothing is selected"),
            // Data files are the game's, not the level's: they can be edited and saved
            // while playing.
            SaveData if now.data.shown.is_none() => Some("No data file is open"),
            SaveData => (!now.data.can_save).then_some("It has no unsaved changes"),
            SaveAll if !now.data.unsaved.is_empty() => None,
            SaveAll if !now.level_unsaved => Some("Nothing unsaved"),
            Undo if now.data.keys || now.import_keys => now.undo.is_none().then_some("Nothing to undo"),
            Redo if now.data.keys || now.import_keys => now.redo.is_none().then_some("Nothing to redo"),
            // Looking at the game from outside it, what's playing can be selected.
            SelectAll | InvertSelection if now.detached => None,
            DeselectAll if now.detached && now.selected > 0 => None,
            _ if now.playing => Some(editing),
            Undo if now.undo.is_none() && !now.picking_colour => Some("Nothing to undo"),
            Redo if now.redo.is_none() => Some("Nothing to redo"),
            ResetGameWindow if !now.window_kept => Some("The game's window opens at the project's size already"),
            Redo if now.colour_changed => Some("A colour is being picked"),
            Duplicate | Delete | Rename | HideSelected | DropToFloor | DeselectAll if now.selected == 0 => {
                Some("Nothing is selected")
            }
            _ => None,
        }
    }
}

/// What the menus need to know to grey out lines.
#[derive(Clone, Debug, Default)]
pub struct MenuContext {
    pub playing: bool,
    /// While playing: the editor holds the game still (Pause).
    pub held: bool,
    /// While playing: the view is detached from the player.
    pub detached: bool,
    /// ...from the start, by Simulate.
    pub simulating: bool,
    /// How many objects are selected.
    pub selected: usize,
    /// What Undo and Redo would do, e.g. "Move TV".
    pub undo: Option<String>,
    pub redo: Option<String>,
    /// The Content Browser has the keys: Delete, Ctrl+D, F2... are its own.
    pub content_keys: bool,
    /// The open data files; while their tab has the keys, `undo` and `redo` above are
    /// the shown one's.
    pub data: DataNow,
    /// The Import Settings tab has the keys: `undo` and `redo` above are its own. (It has
    /// nothing to save: Save Level's keys stay the level's.)
    pub import_keys: bool,
    /// ...or the Model tab has them.
    pub model_keys: bool,
    /// The point or event chosen in it then: Delete, Duplicate and Rename are for that.
    pub point: Option<String>,
    /// ...or the Texture or the Sound tab has them.
    pub picture_or_sound_keys: bool,
    /// The Particle System tab has them with an emitter chosen: Delete, Duplicate and
    /// Rename are for that.
    pub emitter_keys: bool,
    /// The Data Table tab has them with a row chosen: Delete, Duplicate and Rename are for
    /// that.
    pub row_keys: bool,
    /// Keys of a curve are chosen in the Curve tab, which has the keys: Delete is for them.
    pub curve_keys: bool,
    /// The Timeline has the keys: Delete is its own, the level's other commands aren't.
    pub timeline_keys: bool,
    /// The level has unsaved changes.
    pub level_unsaved: bool,
    /// A menu or popup was open last frame: Esc and the keys were its.
    pub menu_open: bool,
    /// An object picker's eyedropper was on last frame, or the colour picker
    /// had the focus or the mouse: Esc ends it (and only it), the other
    /// shortcuts work as ever.
    pub picking: bool,
    /// The colour picker is open: Undo takes back the colour being picked
    /// first, even with nothing else to undo.
    pub picking_colour: bool,
    /// ...and has changed the colour: nothing to redo after that change.
    pub colour_changed: bool,
    /// The person's keys (Preferences > Shortcuts).
    pub keymap: Keymap,
    /// The viewport camera flies (right mouse button held): the keys are its
    /// (Preferences > Shortcuts > Flying), as in Unreal's viewport.
    pub flying: bool,
    /// The game's C++ is being built (Build C++).
    pub building: bool,
    /// The project has C++ to build (a CMakeLists.txt).
    pub can_build: bool,
    /// The game is being exported (Export Game), or its folder chosen.
    pub exporting: bool,
    /// Where Play plays (Preferences).
    pub play_in: PlayIn,
    /// The game's own window opens where the person left it, not as it first did.
    pub window_kept: bool,
}

impl MenuContext {
    pub fn new(playing: bool, state: &EditorState, history: &EditorHistory, keymap: &Keymap) -> Self {
        let data = state.data.now();
        let import_keys = state.tab_steps_have_keys();
        let (undo, redo) = match data.keys {
            true => (data.undo.clone(), data.redo.clone()),
            false if import_keys => state.tab_steps(),
            false => (history.next_label(HistoryRequest::Undo).map(str::to_owned), history.next_label(HistoryRequest::Redo).map(str::to_owned)),
        };
        Self {
            keymap: keymap.clone(),
            playing,
            held: false,
            detached: false,
            simulating: false,
            selected: state.selected.all().len(),
            undo,
            redo,
            data,
            import_keys,
            model_keys: state.models.with_keys().is_some(),
            point: state.models.point_with_keys(),
            picture_or_sound_keys: state.textures.with_keys().is_some()
                || state.sounds.with_keys().is_some()
                || state.anim_states.with_keys().is_some()
                || state.materials.with_keys().is_some()
                || state.particle_systems.with_keys().is_some(),
            emitter_keys: state.particle_systems.emitter_with_keys().is_some(),
            row_keys: state.data.tables.row_with_keys().is_some(),
            curve_keys: state.data.curves.keys_with_keys(),
            timeline_keys: state.timeline.has_keys(),
            level_unsaved: history.unsaved(),
            content_keys: state.content.has_keys(),
            menu_open: state.menu_open,
            picking: state.eyedropper_on || state.colour_picker.escape,
            picking_colour: state.colour_picker.open,
            colour_changed: state.colour_picker.changed,
            flying: false,
            building: state.cpp_build.is_running(),
            can_build: state.cpp_build.has_cpp,
            exporting: state.exports.is_running() || state.exports.is_choosing(),
            play_in: PlayIn::default(),
            window_kept: false,
        }
    }
}

/// A line of a menu.
#[derive(Clone, Debug, PartialEq)]
pub enum Entry {
    /// A section's name, as Unreal's ("LOAD AND SAVE").
    Heading(&'static str),
    Separator,
    Command(MenuCommand),
    /// Icon, label and what's in it.
    Submenu(&'static str, &'static str, Vec<Entry>),
    /// The levels in `assets/levels/`, each opening it.
    LevelList,
    /// The panels and Load Layout (`layout::window_menu`).
    Panels,
    /// The sliders of the sound volumes.
    SoundVolumes,
    /// Where Play plays, the same choice as on the top bar.
    PlayOptions,
    /// The viewport's mouse and keys.
    Controls,
}

/// What's in each menu, in Unreal's order and sections.
pub fn entries(menu: Menu) -> Vec<Entry> {
    use Entry::*;
    use MenuCommand as C;
    match menu {
        Menu::File => vec![
            Heading("LEVEL"),
            Submenu(
                icons::FILE_PLUS,
                "New Level",
                vec![Command(C::NewLevel(Template::Empty)), Command(C::NewLevel(Template::Demo))],
            ),
            Submenu(icons::FOLDER_OPEN, "Open Level", vec![LevelList]),
            Command(C::SaveLevel),
            Command(C::SaveLevelAs),
            Separator,
            Heading("SAVE"),
            Command(C::SaveData),
            Command(C::SaveAll),
            Separator,
            Command(C::Exit),
        ],
        Menu::Edit => vec![
            Heading("HISTORY"),
            Command(C::Undo),
            Command(C::Redo),
            Separator,
            Heading("EDIT"),
            Command(C::Duplicate),
            Command(C::Delete),
            Separator,
            Heading("PLAY"),
            Command(C::Play),
            Submenu(icons::PLAY, "Play In", vec![PlayOptions, Separator, Command(C::ResetGameWindow)]),
            Command(C::Simulate),
            Command(C::Pause),
            Command(C::Step),
            Command(C::Detach),
            Command(C::KeepChanges),
            Command(C::Stop),
            Separator,
            Heading("SETTINGS"),
            Command(C::Preferences),
            Command(C::ProjectSettings),
        ],
        Menu::Window => vec![Panels],
        Menu::Tools => vec![
            Heading("C++"),
            Command(C::NewCppClass),
            Command(C::OpenCppProject),
            Separator,
            Heading("AUDIO"),
            Submenu(icons::SPEAKER_HIGH, "Sound Volumes", vec![SoundVolumes]),
        ],
        Menu::Build => vec![
            Heading("LIGHTING"),
            Command(C::BakeLighting),
            Separator,
            Heading("LEVEL"),
            Command(C::CheckLevel),
            Separator,
            Heading("C++"),
            Command(C::BuildCpp),
            Command(C::CancelBuild),
            Command(C::HotReload),
        ],
        Menu::Select => vec![
            Heading("SELECTION"),
            Command(C::SelectAll),
            Command(C::DeselectAll),
            Command(C::InvertSelection),
        ],
        Menu::Object => vec![
            Heading("OBJECT"),
            Submenu(
                icons::PENCIL_SIMPLE,
                "Edit",
                vec![Command(C::Duplicate), Command(C::Delete), Command(C::Rename)],
            ),
            Submenu(icons::EYE, "Visibility", vec![Command(C::HideSelected), Command(C::ShowAll)]),
            Submenu(icons::ARROWS_OUT_CARDINAL, "Transform", vec![Command(C::DropToFloor)]),
        ],
        Menu::Help => vec![Heading("HELP"), Submenu(icons::KEYBOARD, "Editor Controls", vec![Controls])],
    }
}

/// The commands in a list of lines, submenus too, in order.
#[cfg(test)]
pub fn commands_in(entries: &[Entry]) -> Vec<MenuCommand> {
    let mut found = Vec::new();
    for entry in entries {
        match entry {
            Entry::Command(command) => found.push(*command),
            Entry::Submenu(_, _, inside) => found.extend(commands_in(inside)),
            _ => {}
        }
    }
    found
}

/// The command whose shortcut was just pressed, if it can run now. None while a
/// menu is open (Esc closes it, as in Unreal, and doesn't unselect too); the
/// commands on the selection wait while the Content Browser has the keys (its
/// Delete, Ctrl+D, F2 are for its files), but Undo, Save... work wherever. Two
/// commands share a key only if they never run at the same time (Esc: Unselect
/// All while editing, Stop while playing). Save Level's are the shown data file's
/// while its tab has the keys, also with nothing to save (then that's said, rather than
/// the level saved or the game told); the level's selection then waits as for Assets.
pub fn shortcut_command(keys: &ButtonInput<KeyCode>, now: &MenuContext) -> Option<MenuCommand> {
    if now.menu_open || now.flying {
        return None;
    }
    // Esc ends the eyedropper, as Unreal's actor picker mode, not Unselect All.
    if now.picking && keys.just_pressed(KeyCode::Escape) {
        return None;
    }
    if now.data.keys && now.keymap.pressed(Command::Menu(MenuCommand::SaveLevel), keys) {
        return Some(MenuCommand::SaveData);
    }
    MenuCommand::ALL
        .into_iter()
        .filter(|c| c.why_not(now).is_none())
        // Esc is Stop's while playing, also where Deselect All can run (detached).
        .filter(|c| !(now.playing && *c == MenuCommand::DeselectAll))
        // (The Timeline's Delete is its own: its keys or track; the Data Table tab's Delete,
        // Ctrl+D and F2 are for its chosen row.)
        .filter(|c| {
            let rows = now.row_keys && matches!(c, MenuCommand::Duplicate | MenuCommand::Delete | MenuCommand::Rename);
            !((now.content_keys || now.data.keys || now.import_keys) && c.acts_on_selection()) || ((now.timeline_keys || now.curve_keys) && *c == MenuCommand::Delete) || rows
        })
        .find(|c| now.keymap.pressed(Command::Menu(*c), keys))
}

/// Opens the dropdown of `button` (drawn in the `Ui` whose id is `parent`) as
/// a click on it would: for the screenshot flags `--menu` and `--top-bar-menu`.
pub fn force_open(ctx: &egui::Context, parent: egui::Id, button: &egui::Response) {
    // Where egui puts a menu opened by its button.
    let at = button.rect.left_bottom()
        + egui::vec2(-egui::Frame::menu(&ctx.style()).total_margin().left, ctx.style().spacing.menu_spacing);
    let mut open = egui::menu::BarState::load(ctx, parent);
    **open = Some(egui::menu::MenuRoot::new(at, button.id));
    open.store(ctx, parent);
}

/// Whether a menu or popup was on screen this frame or the last: a menu of the
/// bar or a dropdown, a combo box or colour picker, a right-click menu, a modal
/// (egui draws them all on its foreground layer). Only what was drawn counts:
/// egui keeps a popup "open" in its memory until the widget that owns it is drawn
/// again, which a closed or hidden tab never is.
pub fn menus_open(ctx: &egui::Context) -> bool {
    ctx.memory(|m| m.areas().visible_layer_ids().iter().any(|l| l.order == egui::Order::Foreground))
}

// ---------------------------------------------------------------------------
// Drawing
// ---------------------------------------------------------------------------

/// What drawing a menu may need besides the commands.
/// (The resources stay `ResMut`, so they're only marked changed when changed.)
pub struct MenuParts<'a, 'l, 'v, 'w, 's> {
    pub layout: &'a mut ResMut<'l, EditorLayout>,
    pub volumes: &'a mut ResMut<'v, SoundVolumes>,
    /// The project's sound groups, a slider each under Tools > Sound Volumes.
    pub sound_groups: Vec<String>,
    pub commands: &'a mut Commands<'w, 's>,
    /// A level chosen under File > Open Level.
    pub open: Option<PathBuf>,
    /// Where Play plays from now on, chosen under Edit > Play In.
    pub play_in: Option<PlayIn>,
}

/// Draws the line of a command in an open menu; true if it was clicked.
pub fn command_line(ui: &mut egui::Ui, command: MenuCommand, now: &MenuContext) -> bool {
    let step = match command {
        MenuCommand::Undo => now.undo.as_deref(),
        MenuCommand::Redo => now.redo.as_deref(),
        MenuCommand::Duplicate | MenuCommand::Delete | MenuCommand::Rename => now.point.as_deref(),
        _ => None,
    };
    let (words, icon) = command.shown(now);
    let label = match step {
        Some(step) => format!("{words} {step}"),
        None => words.to_owned(),
    };
    let why_not = command.why_not(now);
    let keys = command.keys_now(now);
    theme::menu_line(ui, icon, &label, &keys, why_not.is_none(), why_not.unwrap_or("")).clicked()
}

/// Draws `entries` in an open menu; gives the command clicked.
pub fn draw(ui: &mut egui::Ui, entries: &[Entry], now: &MenuContext, parts: &mut MenuParts<'_, '_, '_, '_, '_>) -> Option<MenuCommand> {
    ui.set_min_width(240.0);
    let mut clicked = None;
    for entry in entries {
        match entry {
            Entry::Heading(text) => theme::menu_heading(ui, text),
            Entry::Separator => {
                ui.separator();
            }
            Entry::Command(command) => {
                if command_line(ui, *command, now) {
                    clicked = Some(*command);
                }
            }
            Entry::Submenu(icon, label, inside) => {
                if let Some(Some(command)) = theme::submenu(ui, icon, label, |ui| draw(ui, inside, now, parts)).inner {
                    clicked = Some(command);
                }
            }
            Entry::LevelList => {
                let files = level_files();
                if files.is_empty() {
                    ui.label(egui::RichText::new("No levels in assets/levels yet").color(theme::TEXT_DIM));
                }
                for file in files {
                    let name = file.file_name().and_then(|f| f.to_str()).unwrap_or("?");
                    let name = name.trim_end_matches(&format!(".{LEVEL_EXTENSION}")).to_owned();
                    if theme::menu_row(ui, icons::FILE, &name, "", true).clicked() {
                        parts.open = Some(file);
                    }
                }
            }
            Entry::Panels => window_menu(ui, parts.layout),
            Entry::SoundVolumes => {
                let mut edited = parts.volumes.clone();
                volume_menu(ui, &mut edited, &parts.sound_groups, parts.commands);
                parts.volumes.set_if_neq(edited);
            }
            Entry::PlayOptions => {
                for place in PlayIn::ALL {
                    if place.line(ui, now.play_in) {
                        parts.play_in = Some(place);
                        ui.close_menu();
                    }
                }
            }
            Entry::Controls => {
                ui.label(crate::shortcuts::controls(&now.keymap));
            }
        }
    }
    clicked
}

// ---------------------------------------------------------------------------
// What the commands do
// ---------------------------------------------------------------------------

/// A new level from `template`, with the project's colour levels and dither
/// (Project Settings > Rendering > New Levels).
fn new_level(world: &World, template: Template) -> Level {
    let mut level = match template {
        Template::Empty => Level::empty("Untitled"),
        Template::Demo => demo_level(),
    };
    let rendering = world.get_resource::<nos_engine::project::ProjectSettings>().map(|p| p.rendering.clone()).unwrap_or_default();
    rendering.new_level_look(&mut level);
    level
}

/// Runs `command` (from a menu or its shortcut).
pub fn run(world: &mut World, command: MenuCommand) {
    use MenuCommand::*;
    // The colour picker open: Undo takes back its colour first, a save keeps
    // it first; the command runs once it has ended (`end_colour_picker`).
    let state = world.resource::<EditorState>();
    let (data_keys, import_keys) = (state.data.has_keys(), state.tab_steps_have_keys());
    let states_keys = state.anim_states.with_keys().is_some();
    let material_keys = state.materials.with_keys().is_some();
    let particle_keys = state.particle_systems.with_keys().is_some();
    let timeline_keys = state.timeline.has_keys();
    if let Some(end) = crate::colour_picker::ends_before(command).filter(|_| !((data_keys || import_keys) && matches!(command, Undo | Redo))) {
        let mut state = world.resource_mut::<EditorState>();
        if state.colour_picker.open {
            state.colour_picker.then = Some((end, command));
            return;
        }
    }
    if matches!(command, Duplicate | Delete | Rename | HideSelected | DropToFloor | KeepChanges) && world.resource::<EditorState>().models.with_keys().is_some() {
        return crate::model_tab::act_on_point(world, command);
    }
    if matches!(command, Duplicate | Delete | Rename) && world.resource::<EditorState>().particle_systems.emitter_with_keys().is_some() {
        return crate::particle_tab::act_on_emitter(world, command);
    }
    if matches!(command, Duplicate | Delete | Rename) && world.resource::<EditorState>().data.tables.row_with_keys().is_some() {
        return crate::table_tab::act_on_row(world, command);
    }
    if command == Delete && world.resource::<EditorState>().data.curves.keys_with_keys() {
        return crate::curve_tab::delete_chosen(world); // its chosen keys
    }
    if command == Delete && timeline_keys {
        return crate::timeline::delete_chosen(world); // its keys or track
    }
    let state = world.resource::<EditorState>();
    if matches!(command, Duplicate | Delete | Rename | HideSelected | DropToFloor | KeepChanges) && (state.textures.with_keys().is_some() || state.sounds.with_keys().is_some() || states_keys || material_keys || particle_keys || timeline_keys) {
        return; // not for the level behind the Texture, Sound, Animation States, Material, Particle System or Timeline tab
    }
    // Run from a menu while the Data File tab has the keys: the level's from here on, so
    // the next Undo takes this back, not the data file's last change.
    if command.acts_on_selection() {
        world.resource_mut::<EditorState>().level_has_keys();
    }
    let selected = world.resource::<EditorState>().selected.all().to_vec();
    let leave = |world: &mut World, to: Leave| world.resource_mut::<EditorState>().leaving = Some(Leaving::new(to));
    match command {
        NewLevel(template) => {
            let level = new_level(world, template);
            leave(world, Leave::New(level.into()));
        }
        SaveLevel => {
            let current = world.resource::<CurrentLevel>().clone();
            if let Some(save) = save_level(&mut world.resource_mut::<EditorState>(), &current) {
                world.send_event(save);
            }
        }
        SaveLevelAs => {
            let current = world.resource::<CurrentLevel>().clone();
            open_save_as(&mut world.resource_mut::<EditorState>(), &current);
        }
        SaveData => data_assets::save_shown(world),
        SaveAll => {
            let level = world.resource::<EditorHistory>().unsaved() && !crate::details::is_playing(world);
            if level {
                run(world, SaveLevel);
            }
            data_assets::save_all(world);
        }
        Exit => leave(world, Leave::Exit),
        Undo | Redo if data_keys => data_assets::undo_or_redo(world, command == Redo),
        Undo | Redo if states_keys => crate::states_tab::undo_or_redo(world, command == Redo),
        Undo | Redo if material_keys => crate::material_tab::undo_or_redo(world, command == Redo),
        Undo | Redo if particle_keys => crate::particle_tab::undo_or_redo(world, command == Redo),
        Undo | Redo if timeline_keys => crate::timeline::undo_or_redo(world, command == Redo),
        Undo | Redo if import_keys => crate::import_settings::undo_or_redo(world, command == Redo),
        Undo => world.resource_mut::<EditorHistory>().request = Some(HistoryRequest::Undo),
        Redo => world.resource_mut::<EditorHistory>().request = Some(HistoryRequest::Redo),
        Duplicate => crate::outliner::duplicate(world, &selected),
        Delete => crate::outliner::delete(world, &selected),
        BakeLighting => {
            world.send_event(BakeLightingRequest);
            let per_pixel = world.get_resource::<ActiveLightingMethod>().is_some_and(|m| m.0 == LightingMethod::PerPixel);
            if per_pixel {
                // The Baked lights into lightmaps; the vertex colours wait until
                // the picture is lit per vertex again.
                world.send_event(nos_engine::lightmap::BakeLightmapsRequest);
            }
            let mut state = world.resource_mut::<EditorState>();
            if per_pixel {
                if state.lightmap_build.is_none() {
                    state.lightmap_build = Some(state.toasts.pending("Baking lightmaps"));
                }
            } else if state.lighting_build.is_none() {
                // A pending toast (Unreal's "Building lighting"), until the bake reports (`toast`).
                state.lighting_build = Some(state.toasts.pending("Baking lighting"));
            }
        }
        SelectAll | InvertSelection => {
            let mut selectable =
                world.query_filtered::<Entity, (With<LevelObject>, Without<HiddenInEditor>, Without<Locked>)>();
            let mut all: Vec<Entity> = selectable.iter(world).collect();
            if command == InvertSelection {
                all.retain(|e| !selected.contains(e));
            }
            world.resource_mut::<EditorState>().selected.set(all);
        }
        DeselectAll => world.resource_mut::<EditorState>().selected.clear(),
        Rename => {
            let Some(main) = world.resource::<EditorState>().selected.main() else { return };
            if world.get::<LevelObject>(main).is_none() {
                return; // a part of a model, which isn't the level's to name
            }
            let name = world.get::<Name>(main).map(|n| n.to_string()).unwrap_or_default();
            let mut state = world.resource_mut::<EditorState>();
            state.outliner.start_renaming(main, name);
            state.open_tab = Some(EditorTab::Scene);
        }
        HideSelected => selection::set_hidden(world, &selected, true),
        ShowAll => selection::show_all(world),
        DropToFloor => world.resource_mut::<EditorState>().drop_to_floor = true,
        Play => own_program::play(world, None),
        Simulate => crate::detach::play(world, true),
        Stop => {
            world.resource_mut::<NextState<EngineMode>>().set(EngineMode::Editing);
        }
        Pause => crate::play_pause::pause_or_resume(world),
        Step => nos_engine::pause::step_frame(world),
        Detach => crate::detach::detach_or_return(world),
        KeepChanges => crate::keep::keep(world, &selected),
        ResetGameWindow => crate::new_window::reset(world),
        ProjectSettings => world.resource_mut::<EditorState>().open_tab = Some(EditorTab::ProjectSettings),
        Preferences => world.resource_mut::<EditorState>().open_tab = Some(EditorTab::Preferences),
        HotReload => match world.get_resource_mut::<CppHotReload>() {
            // Said by the toasts as it's done (`toast::report_hot_reload`).
            Some(mut hot) => hot.reload_now(),
            None => {
                world.resource_mut::<EditorState>().toasts.info("The project has no C++ to reload");
            }
        },
        CheckLevel => crate::messages_tab::check_level_and_show(world),
        BuildCpp => crate::build_cpp::start_build(world),
        CancelBuild => crate::build_cpp::cancel_build(world),
        NewCppClass => crate::cpp_classes::open_new_class(world, None),
        OpenCppProject => crate::build_cpp::open_cpp_project(world),
        ExportGame => crate::export_game::start_export(world),
        ExportSettings => crate::export_game::open_settings(world),
    }
}

/// After the panels are drawn: whether a menu is open, for the next frame's keys.
pub fn note_open_menus(mut contexts: EguiContexts, mut state: ResMut<EditorState>) {
    let Some(ctx) = contexts.try_ctx_mut() else { return };
    // An array element being dragged: Esc is the drag's (Unreal's), not
    // Unselect All or Stop.
    let open = menus_open(ctx) || crate::array_field::is_dragging(ctx);
    if state.menu_open != open {
        state.menu_open = open;
    }
    let typing = ctx.wants_keyboard_input();
    if state.typing != typing {
        state.typing = typing;
    }
}

/// Runs the command whose shortcut was pressed, as the menu would: while editing,
/// and while playing with the view detached from the player (the rest of the time
/// the keys are the game's, but for `camera::play_in_editor_keys`).
pub fn menu_shortcuts(
    mut contexts: EguiContexts,
    keys: Res<ButtonInput<KeyCode>>,
    state: Res<EditorState>,
    history: Res<EditorHistory>,
    mode: Res<State<EngineMode>>,
    preferences: Res<Preferences>,
    mouse: Res<ButtonInput<MouseButton>>,
    detached: Option<Res<ViewDetached>>,
    mut commands: Commands,
) {
    if contexts.try_ctx_mut().is_none_or(|c| c.wants_keyboard_input()) {
        return;
    }
    if state.leaving.is_some() {
        return; // the question about saving is open
    }
    let mut now = MenuContext::new(*mode.get() == EngineMode::Playing, &state, &history, &preferences.shortcuts);
    now.flying = mouse.pressed(MouseButton::Right);
    now.detached = view_detached(detached);
    let Some(command) = shortcut_command(&keys, &now) else { return };
    // Undo waits while something is being dragged, so a whole drag is one step.
    // (With the colour picker open, it ends the pick first: `run`.)
    if matches!(command, MenuCommand::Undo | MenuCommand::Redo) && history.busy() && !now.data.keys && !now.import_keys {
        return;
    }
    commands.queue(move |world: &mut World| run(world, command));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn world() -> World {
        let mut world = World::new();
        world.init_resource::<EditorState>();
        world.init_resource::<EditorHistory>();
        world.init_resource::<CurrentLevel>();
        world.init_resource::<LevelFolders>();
        world.init_resource::<nos_engine::bake::BakeCountdown>();
        world.init_resource::<Events<LevelCommand>>();
        world.init_resource::<Events<BakeLightingRequest>>();
        world.init_resource::<Events<nos_engine::lightmap::BakeLightmapsRequest>>();
        world.init_resource::<NextState<EngineMode>>();
        world
    }

    fn add(world: &mut World, name: &str) -> Entity {
        spawn_object(world, &LevelObjectData::new(name, Transform::IDENTITY, ObjectKind::Empty))
    }

    fn select(world: &mut World, entities: &[Entity]) {
        world.resource_mut::<EditorState>().selected.set(entities.iter().copied());
    }

    fn selected(world: &World) -> Vec<Entity> {
        world.resource::<EditorState>().selected.all().to_vec()
    }

    fn keys(held: &[KeyCode], pressed: KeyCode) -> ButtonInput<KeyCode> {
        let mut keys = ButtonInput::default();
        for key in held {
            keys.press(*key);
        }
        keys.clear_just_pressed(KeyCode::ControlLeft);
        keys.press(pressed);
        keys
    }

    #[test]
    fn the_menus_are_unreals_in_its_order() {
        let names: Vec<_> = Menu::ALL.iter().map(|m| m.name()).collect();
        assert_eq!(names, ["File", "Edit", "Window", "Tools", "Build", "Select", "Object", "Help"]);
        assert_eq!(Menu::named("object"), Some(Menu::Object));
    }

    #[test]
    fn each_menu_has_its_lines_in_unreals_order() {
        use MenuCommand as C;
        let lines = |menu| commands_in(&entries(menu));
        assert_eq!(lines(Menu::File), [C::NewLevel(Template::Empty), C::NewLevel(Template::Demo), C::SaveLevel, C::SaveLevelAs, C::SaveData, C::SaveAll, C::Exit]);
        assert_eq!(lines(Menu::Edit), [C::Undo, C::Redo, C::Duplicate, C::Delete, C::Play, C::ResetGameWindow, C::Simulate, C::Pause, C::Step, C::Detach, C::KeepChanges, C::Stop, C::Preferences, C::ProjectSettings]);
        assert_eq!(lines(Menu::Build), [C::BakeLighting, C::CheckLevel, C::BuildCpp, C::CancelBuild, C::HotReload]);
        assert_eq!(lines(Menu::Select), [C::SelectAll, C::DeselectAll, C::InvertSelection]);
        assert_eq!(lines(Menu::Object), [C::Duplicate, C::Delete, C::Rename, C::HideSelected, C::ShowAll, C::DropToFloor]);
        assert!(entries(Menu::File).contains(&Entry::Submenu(icons::FOLDER_OPEN, "Open Level", vec![Entry::LevelList])));
        assert_eq!(entries(Menu::Window), [Entry::Panels]);
        assert_eq!(commands_in(&entries(Menu::Tools)), [C::NewCppClass, C::OpenCppProject]);
        // Every command is somewhere in the bar or on the main toolbar.
        let mut all: Vec<_> = Menu::ALL.into_iter().flat_map(lines).collect();
        for playing in [false, true] {
            all.extend(crate::toolbar::tools(playing).iter().filter_map(|t| t.command()));
        }
        // And in the top bar's dropdowns (Export's).
        for tool in crate::toolbar::tools(false) {
            all.extend(crate::toolbar::dropdown(tool).into_iter().filter_map(|line| match line {
                crate::toolbar::Line::Command(command) => Some(command),
                _ => None,
            }));
        }
        for command in MenuCommand::ALL {
            assert!(all.contains(&command), "{command:?} in a menu or on the toolbar");
        }
        // Sections named as Unreal's, in grey capitals.
        assert_eq!(entries(Menu::File)[0], Entry::Heading("LEVEL"));
        assert_eq!(entries(Menu::Edit)[0], Entry::Heading("HISTORY"));
    }

    #[test]
    fn shortcuts_are_unreals_and_shown_as_it_writes_them() {
        use MenuCommand as C;
        let keymap = Keymap::default();
        let shown: Vec<(C, String)> = MenuCommand::ALL.into_iter().map(|c| (c, c.shortcut_text(&keymap))).collect();
        let text = |c| shown.iter().find(|(s, _)| *s == c).unwrap().1.clone();
        assert_eq!(text(C::NewLevel(Template::Empty)), "Ctrl+N");
        assert_eq!(text(C::SaveLevel), "Ctrl+S");
        assert_eq!(text(C::SaveLevelAs), "Ctrl+Alt+S");
        assert_eq!((text(C::SaveAll), text(C::SaveData)), ("Ctrl+Shift+S".into(), String::new()), "its tab's are Save Level's");
        assert_eq!(text(C::Undo), "Ctrl+Z");
        assert_eq!(text(C::Redo), "Ctrl+Y");
        assert_eq!(text(C::Duplicate), "Ctrl+D");
        assert_eq!(text(C::Delete), "Delete");
        assert_eq!(text(C::BakeLighting), "Ctrl+Shift+;");
        assert_eq!(text(C::BuildCpp), "Ctrl+Alt+F11", "Unreal's Live Coding keys: build, then reload");
        assert_eq!((text(C::HotReload), text(C::CancelBuild)), (String::new(), String::new()));
        assert_eq!(text(C::SelectAll), "Ctrl+A");
        assert_eq!(text(C::DeselectAll), "Esc");
        assert_eq!(text(C::InvertSelection), "Ctrl+I");
        assert_eq!(text(C::Rename), "F2");
        assert_eq!(text(C::HideSelected), "H");
        assert_eq!(text(C::ShowAll), "Ctrl+H");
        assert_eq!(text(C::DropToFloor), "End");
        assert_eq!((text(C::Play), text(C::Simulate)), ("Alt+P".into(), "Alt+S".into()));
        assert_eq!(text(C::Stop), "Esc");
        assert_eq!((text(C::Pause), text(C::Step)), ("Pause".into(), String::new()), "Step has none there either");
        assert_eq!((text(C::Detach), text(C::KeepChanges)), ("F8".into(), "K".into()));
        assert_eq!(text(C::Exit), "");
        // No two commands that can run at the same time share a key (Esc is Unselect
        // All while editing, Stop while playing).
        let can_run_together = |a: C, b: C| {
            [false, true].into_iter().any(|playing| {
                let now = MenuContext { playing, selected: 1, undo: Some("Move".into()), redo: Some("Move".into()), ..default() };
                a.why_not(&now).is_none() && b.why_not(&now).is_none()
            })
        };
        for (i, a) in MenuCommand::ALL.iter().enumerate() {
            for b in &MenuCommand::ALL[i + 1..] {
                let shared = keymap.chords(Command::Menu(*a)).iter().any(|s| keymap.chords(Command::Menu(*b)).contains(s));
                assert!(!(shared && can_run_together(*a, *b)), "{a:?} and {b:?} share a key");
            }
        }
    }

    #[test]
    fn each_shortcut_runs_the_command_its_menu_line_shows() {
        let now = MenuContext { selected: 1, undo: Some("Move".into()), redo: Some("Move".into()), can_build: true, level_unsaved: true, ..default() };
        let playing = MenuContext { playing: true, ..now.clone() };
        for command in MenuCommand::ALL {
            let now = if matches!(command, MenuCommand::Stop | MenuCommand::Pause | MenuCommand::Detach | MenuCommand::KeepChanges) { &playing } else { &now };
            for shortcut in Keymap::default().chords(Command::Menu(command)) {
                let mut held = Vec::new();
                for (on, key) in [(shortcut.ctrl, KeyCode::ControlLeft), (shortcut.shift, KeyCode::ShiftLeft), (shortcut.alt, KeyCode::AltLeft)] {
                    if on {
                        held.push(key);
                    }
                }
                let keys = keys(&held, shortcut.key);
                assert_eq!(shortcut_command(&keys, now), Some(command), "{}", shortcut.text());
            }
        }
        // Exactly its modifiers: Alt+H is the front view, Ctrl+H shows all.
        assert_eq!(shortcut_command(&keys(&[KeyCode::AltLeft], KeyCode::KeyH), &now), None);
        assert_eq!(shortcut_command(&keys(&[KeyCode::ControlRight], KeyCode::KeyH), &now), Some(MenuCommand::ShowAll));
        // Greyed-out lines don't run from their keys either.
        let nothing = MenuContext::default();
        assert_eq!(shortcut_command(&keys(&[], KeyCode::Delete), &nothing), None);
        assert_eq!(shortcut_command(&keys(&[KeyCode::ControlLeft], KeyCode::KeyZ), &nothing), None);
        assert_eq!(shortcut_command(&keys(&[KeyCode::ControlLeft], KeyCode::KeyS), &playing), None);
        // Esc: Unselect All while editing, Stop while playing; Alt+P plays.
        assert_eq!(shortcut_command(&keys(&[], KeyCode::Escape), &now), Some(MenuCommand::DeselectAll));
        assert_eq!(shortcut_command(&keys(&[], KeyCode::Escape), &playing), Some(MenuCommand::Stop));
        assert_eq!(shortcut_command(&keys(&[KeyCode::AltLeft], KeyCode::KeyP), &playing), None);
        // Detached from the player, what's playing can be selected but not
        // deleted; Esc is still Stop.
        let detached = MenuContext { detached: true, ..playing };
        assert_eq!(shortcut_command(&keys(&[], KeyCode::F8), &detached), Some(MenuCommand::Detach), "back");
        assert_eq!(MenuCommand::Detach.shown(&detached).0, "Back to Player");
        let simulating = MenuContext { simulating: true, ..detached.clone() };
        assert_eq!(MenuCommand::Detach.shown(&simulating).0, "Control Player");
        assert_eq!(shortcut_command(&keys(&[KeyCode::AltLeft], KeyCode::KeyS), &simulating), None, "already playing");
        assert_eq!(shortcut_command(&keys(&[KeyCode::ControlLeft], KeyCode::KeyA), &detached), Some(MenuCommand::SelectAll));
        assert_eq!(MenuCommand::DeselectAll.why_not(&detached), None);
        assert_eq!(shortcut_command(&keys(&[], KeyCode::Escape), &detached), Some(MenuCommand::Stop));
        assert_eq!(shortcut_command(&keys(&[], KeyCode::Delete), &detached), None);
        assert_eq!(shortcut_command(&keys(&[KeyCode::ControlLeft], KeyCode::KeyZ), &detached), None);
    }

    #[test]
    fn a_persons_shortcut_runs_its_command_and_shows_in_its_menu_line() {
        let mut keymap = Keymap::default();
        let save = Command::Menu(MenuCommand::SaveLevel);
        keymap.set(save, vec![crate::shortcuts::Chord::ctrl(KeyCode::KeyS).shift()]);
        let now = MenuContext { keymap: keymap.clone(), ..default() };
        let ctrl_shift_s = keys(&[KeyCode::ControlLeft, KeyCode::ShiftLeft], KeyCode::KeyS);
        assert_eq!(shortcut_command(&ctrl_shift_s, &now), Some(MenuCommand::SaveLevel));
        assert_eq!(shortcut_command(&keys(&[KeyCode::ControlLeft], KeyCode::KeyS), &now), None, "the old keys no longer");
        assert_eq!(MenuCommand::SaveLevel.shortcut_text(&keymap), "Ctrl+Shift+S");
        assert_eq!(MenuCommand::SaveLevel.tooltip(&now), "Save Level (Ctrl+Shift+S)");
    }

    #[test]
    fn while_flying_the_keys_are_the_cameras() {
        use crate::shortcuts::Fly;
        // Delete on Q (no warning: flying keys only clash with flying keys).
        let mut keymap = Keymap::default();
        keymap.set(Command::Menu(MenuCommand::Delete), vec![Chord::key(KeyCode::KeyQ)]);
        let q = keys(&[], KeyCode::KeyQ);
        let editing = MenuContext { selected: 1, keymap: keymap.clone(), ..default() };
        assert_eq!(shortcut_command(&q, &editing), Some(MenuCommand::Delete));
        let flying = MenuContext { flying: true, ..editing };
        assert_eq!(shortcut_command(&q, &flying), None, "Q flies down, nothing deleted");
        assert!(keymap.held(Command::Fly(Fly::Down), &q));
    }

    #[test]
    fn undo_and_save_work_wherever_the_keys_are_but_not_over_an_open_menu() {
        use MenuCommand as C;
        let ctrl = |key| keys(&[KeyCode::ControlLeft], key);
        let browser = MenuContext { selected: 1, undo: Some("Move".into()), content_keys: true, ..default() };
        // The Content Browser has the keys: Undo, Save, New Level, Build still work...
        assert_eq!(shortcut_command(&ctrl(KeyCode::KeyZ), &browser), Some(C::Undo));
        assert_eq!(shortcut_command(&ctrl(KeyCode::KeyS), &browser), Some(C::SaveLevel));
        assert_eq!(shortcut_command(&ctrl(KeyCode::KeyN), &browser), Some(C::NewLevel(Template::Empty)));
        let build = keys(&[KeyCode::ControlLeft, KeyCode::ShiftLeft], KeyCode::Semicolon);
        assert_eq!(shortcut_command(&build, &browser), Some(C::BakeLighting));
        // ...the keys of its own files don't touch the level's selection.
        for (held, key) in [(&[][..], KeyCode::Delete), (&[KeyCode::ControlLeft][..], KeyCode::KeyD), (&[][..], KeyCode::F2), (&[KeyCode::ControlLeft][..], KeyCode::KeyA), (&[][..], KeyCode::Escape)] {
            assert_eq!(shortcut_command(&keys(held, key), &browser), None, "{key:?}");
        }
        // Esc with a menu open closes the menu only, as in Unreal.
        let menu = MenuContext { selected: 1, menu_open: true, ..default() };
        assert_eq!(shortcut_command(&keys(&[], KeyCode::Escape), &menu), None);
        let closed = MenuContext { menu_open: false, ..menu };
        assert_eq!(shortcut_command(&keys(&[], KeyCode::Escape), &closed), Some(C::DeselectAll));
        // With the eyedropper on, Esc is its own; Undo and the rest still work.
        let picking = MenuContext { picking: true, undo: Some("Move".into()), ..closed.clone() };
        assert_eq!(shortcut_command(&keys(&[], KeyCode::Escape), &picking), None);
        assert_eq!(shortcut_command(&ctrl(KeyCode::KeyZ), &picking), Some(C::Undo));
        assert_eq!(shortcut_command(&keys(&[], KeyCode::Delete), &picking), Some(C::Delete));
        // The colour picker open: the shortcuts work (it isn't modal); Undo is
        // there to take back the pick even with nothing else to undo; Esc is
        // the editor's unless the picker has the focus or the mouse.
        let colour = MenuContext { picking_colour: true, ..closed.clone() };
        assert_eq!(shortcut_command(&ctrl(KeyCode::KeyZ), &colour), Some(C::Undo));
        assert_eq!(shortcut_command(&ctrl(KeyCode::KeyS), &colour), Some(C::SaveLevel));
        assert_eq!(shortcut_command(&keys(&[], KeyCode::Delete), &colour), Some(C::Delete));
        assert_eq!(shortcut_command(&keys(&[], KeyCode::Escape), &colour), Some(C::DeselectAll));
        let focused = MenuContext { picking: true, ..colour.clone() };
        assert_eq!(shortcut_command(&keys(&[], KeyCode::Escape), &focused), None);
        // Redo waits once the pick has changed the colour.
        let redo = keys(&[KeyCode::ControlLeft], KeyCode::KeyY);
        let can_redo = MenuContext { redo: Some("Move".into()), ..colour };
        assert_eq!(shortcut_command(&redo, &can_redo), Some(C::Redo));
        let changed = MenuContext { colour_changed: true, ..can_redo };
        assert_eq!(shortcut_command(&redo, &changed), None);
        assert_eq!(C::Redo.why_not(&changed), Some("A colour is being picked"));
        // AltGr (the right Alt alone, as winit gives it on Windows) + S doesn't
        // save: it's an Alt as any (in a text field it types a letter); Ctrl with
        // either Alt + S is Save As.
        let now = MenuContext::default();
        assert_eq!(shortcut_command(&keys(&[KeyCode::AltRight], KeyCode::KeyS), &now), Some(C::Simulate));
        for alt in [KeyCode::AltLeft, KeyCode::AltRight] {
            let save_as = keys(&[KeyCode::ControlLeft, alt], KeyCode::KeyS);
            assert_eq!(shortcut_command(&save_as, &now), Some(C::SaveLevelAs), "{alt:?}");
        }
    }

    #[test]
    fn an_open_menu_or_popup_is_seen() {
        let ctx = egui::Context::default();
        let frame = |menu: bool| {
            let mut input = egui::RawInput::default();
            input.screen_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(400.0, 300.0)));
            let mut open = false;
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| ui.label("panel"));
                if menu {
                    egui::Area::new("menu".into()).kind(egui::UiKind::Menu).order(egui::Order::Foreground).show(ctx, |ui| {
                        ui.label("Undo");
                    });
                }
                // Where `note_open_menus` looks: after the panels, in the same pass.
                open = menus_open(ctx);
            });
            open
        };
        assert!(!frame(false), "panels alone aren't a menu");
        assert!(frame(true));
        assert!(frame(false), "the frame Esc closed it in still counts");
        assert!(!frame(false), "closed");
    }

    #[test]
    fn a_popup_counts_while_drawn_and_not_once_its_tab_is_gone() {
        let ctx = egui::Context::default();
        let id = egui::Id::new("mobility");
        // A combo box in a tab: its button, and its popup below while open.
        let frame = |tab_shown: bool| {
            let mut input = egui::RawInput::default();
            input.screen_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(400.0, 300.0)));
            let mut open = false;
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    if tab_shown {
                        let button = ui.button("Static");
                        let close = egui::PopupCloseBehavior::CloseOnClickOutside;
                        egui::popup_below_widget(ui, id, &button, close, |ui| ui.label("Movable"));
                    }
                });
                open = menus_open(ctx);
            });
            open
        };
        assert!(!frame(true), "closed: just its button");
        ctx.memory_mut(|m| m.open_popup(id));
        assert!(frame(true), "drawn open");
        // Another tab clicked: the combo box isn't drawn, so egui never closes it.
        assert!(frame(false), "the frame it went in still counts");
        assert!(!frame(false), "not on screen, so not open");
        assert!(ctx.memory(|m| m.is_popup_open(id)), "though egui still has it open");
        // Never drawn at all: not open either.
        ctx.memory_mut(|m| m.open_popup(egui::Id::new("stale")));
        assert!(!frame(false));
    }

    #[test]
    fn lines_are_greyed_out_when_they_cant_run() {
        use MenuCommand as C;
        let nothing = MenuContext::default();
        for command in [C::Duplicate, C::Delete, C::Rename, C::HideSelected, C::DropToFloor, C::DeselectAll, C::Undo, C::Redo] {
            assert!(command.why_not(&nothing).is_some(), "{command:?}");
        }
        for command in [C::SaveLevel, C::SelectAll, C::ShowAll, C::BakeLighting, C::Exit, C::NewLevel(Template::Empty), C::Play] {
            assert_eq!(command.why_not(&nothing), None, "{command:?}");
        }
        assert_eq!(C::Stop.why_not(&nothing), Some("Not playing"));
        let playing = MenuContext { playing: true, selected: 2, ..default() };
        assert_eq!(C::SaveLevel.why_not(&playing), Some("Not while playing"));
        assert_eq!(C::Exit.why_not(&playing), None);
        assert_eq!(C::Stop.why_not(&playing), None);
        for command in [C::Play, C::Simulate] {
            assert_eq!((command.why_not(&nothing), command.why_not(&playing)), (None, Some("Already playing")));
        }
        // Pause while playing, Resume in its place while held, and only then Step.
        assert_eq!((C::Pause.why_not(&nothing), C::Step.why_not(&nothing)), (Some("Not playing"), Some("Not playing")));
        assert_eq!((C::Pause.why_not(&playing), C::Pause.shown(&playing).0), (None, "Pause"));
        assert_eq!(C::Step.why_not(&playing), Some("Pause first: it then goes on a frame at a time"));
        let held = MenuContext { held: true, ..playing.clone() };
        assert_eq!((C::Pause.why_not(&held), C::Pause.shown(&held).0, C::Step.why_not(&held)), (None, "Resume", None));
        assert_eq!(C::Pause.tooltip(&held), "Resume (Pause)");
        // Keep Changes while playing, of what's selected.
        assert_eq!((C::KeepChanges.why_not(&playing), C::KeepChanges.why_not(&nothing)), (None, Some("Not playing")));
        assert_eq!(C::KeepChanges.why_not(&MenuContext { model_keys: true, ..playing.clone() }), Some("Click in the level first"));
        assert_eq!(C::KeepChanges.why_not(&MenuContext { selected: 0, ..playing.clone() }), Some("Nothing is selected"));
        // A window somebody resized: its next one can be as the first was.
        assert!(C::ResetGameWindow.why_not(&nothing).is_some());
        assert_eq!(C::ResetGameWindow.why_not(&MenuContext { window_kept: true, ..default() }), None);
        assert_eq!(C::ResetGameWindow.why_not(&MenuContext { window_kept: true, playing: true, ..default() }), Some("Not while playing"));
        assert_eq!(C::HotReload.why_not(&playing), None, "asked while playing, done when play stops");
        // Build C++: once at a time, only with C++ to build; while playing too.
        assert_eq!(C::BuildCpp.why_not(&nothing), Some("The project has no C++ to build (no CMakeLists.txt in its folder)"));
        let can = MenuContext { can_build: true, playing: true, ..default() };
        assert_eq!(C::BuildCpp.why_not(&can), None);
        assert_eq!(C::CancelBuild.why_not(&can), Some("Nothing is being built"));
        let building = MenuContext { building: true, ..can };
        assert_eq!(C::BuildCpp.why_not(&building), Some("Already building: Build > Cancel Build stops it"));
        assert_eq!(C::CancelBuild.why_not(&building), None);
    }

    #[test]
    fn each_command_does_its_job() {
        use MenuCommand as C;
        let mut world = world();
        let [a, b, c] = ["Lamp", "Sofa", "TV"].map(|n| add(&mut world, n));

        run(&mut world, C::SelectAll);
        assert_eq!(selected(&world).len(), 3);
        select(&mut world, &[a]);
        run(&mut world, C::InvertSelection);
        let mut inverted = selected(&world);
        inverted.sort();
        assert_eq!(inverted, { let mut v = vec![b, c]; v.sort(); v });
        run(&mut world, C::DeselectAll);
        assert!(selected(&world).is_empty());

        select(&mut world, &[a]);
        run(&mut world, C::HideSelected);
        assert!(world.get::<HiddenInEditor>(a).is_some());
        run(&mut world, C::ShowAll);
        assert!(world.get::<HiddenInEditor>(a).is_none());

        select(&mut world, &[b]);
        run(&mut world, C::Duplicate);
        let copy = selected(&world)[0];
        assert_ne!(copy, b);
        assert_eq!(world.get::<Name>(copy).unwrap().as_str(), "Sofa 2");
        run(&mut world, C::Delete);
        assert!(world.get_entity(copy).is_err());

        select(&mut world, &[c]);
        run(&mut world, C::Rename);
        let state = world.resource::<EditorState>();
        assert_eq!(state.outliner.renaming_object(), Some((c, "TV")));
        assert_eq!(state.open_tab, Some(EditorTab::Scene));
        run(&mut world, C::ProjectSettings);
        assert_eq!(world.resource::<EditorState>().open_tab, Some(EditorTab::ProjectSettings));
        run(&mut world, C::Preferences);
        assert_eq!(world.resource::<EditorState>().open_tab, Some(EditorTab::Preferences));
        run(&mut world, C::DropToFloor);
        assert!(world.resource::<EditorState>().drop_to_floor);

        run(&mut world, C::Undo);
        assert_eq!(world.resource::<EditorHistory>().request, Some(HistoryRequest::Undo));
        run(&mut world, C::Redo);
        assert_eq!(world.resource::<EditorHistory>().request, Some(HistoryRequest::Redo));

        run(&mut world, C::BakeLighting);
        assert_eq!(world.resource::<Events<BakeLightingRequest>>().len(), 1);
        // Unreal's pending toast, until the bake reports (`toast::report_work`).
        let state = world.resource::<EditorState>();
        let building = state.lighting_build.and_then(|id| state.toasts.get(id)).expect("a toast");
        assert_eq!((building.kind, building.text.as_str()), (crate::toast::ToastKind::Pending, "Baking lighting"));
        run(&mut world, C::BakeLighting);
        let pending = |world: &World| {
            let toasts = world.resource::<EditorState>().toasts.list().iter();
            toasts.filter(|t| t.kind == crate::toast::ToastKind::Pending).count()
        };
        assert_eq!(pending(&world), 1, "one toast for one build at a time");
        // Lit per pixel, lightmaps are baked (the vertex colours wait), with a toast of their own.
        world.insert_resource(ActiveLightingMethod(LightingMethod::PerPixel));
        world.resource_mut::<EditorState>().lighting_build = None;
        run(&mut world, C::BakeLighting);
        assert_eq!(world.resource::<Events<nos_engine::lightmap::BakeLightmapsRequest>>().len(), 1);
        let state = world.resource::<EditorState>();
        assert!(state.lighting_build.is_none());
        let building = state.lightmap_build.and_then(|id| state.toasts.get(id)).expect("a toast");
        assert_eq!((building.kind, building.text.as_str()), (crate::toast::ToastKind::Pending, "Baking lightmaps"));
        run(&mut world, C::BakeLighting);
        assert_eq!(pending(&world), 2, "still one for the lightmaps, beside the vertex bake's");
        world.remove_resource::<ActiveLightingMethod>();

        // No C++ game: said so, nothing built (the editor's own folder has no CMakeLists.txt).
        run(&mut world, C::HotReload);
        let said = world.resource::<EditorState>().toasts.list().iter().any(|t| t.text == "The project has no C++ to reload");
        assert!(said);
        run(&mut world, C::BuildCpp);
        let said = world.resource::<EditorState>().toasts.list().iter().any(|t| t.text == "No C++ to build");
        assert!(said && !world.resource::<EditorState>().cpp_build.is_running());
        run(&mut world, C::CancelBuild);
        let said = world.resource::<EditorState>().toasts.list().iter().any(|t| t.text == "Nothing is being built");
        assert!(said);

        let next = |world: &World| match world.resource::<NextState<EngineMode>>() {
            NextState::Pending(mode) => Some(*mode),
            NextState::Unchanged => None,
        };
        run(&mut world, C::Play);
        assert_eq!(next(&world), Some(EngineMode::Playing));
        run(&mut world, C::Stop);
        assert_eq!(next(&world), Some(EngineMode::Editing));

        // Not saved yet: Save asks for a name, as Save As does.
        run(&mut world, C::SaveLevel);
        assert!(world.resource::<EditorState>().show_save_as);
        world.resource_mut::<EditorState>().show_save_as = false;
        run(&mut world, C::SaveLevelAs);
        assert!(world.resource::<EditorState>().show_save_as);
        // Saved before: Save writes it to its file.
        world.resource_mut::<CurrentLevel>().path = Some("levels/Flat.level.ron".into());
        run(&mut world, C::SaveLevel);
        let mut saves = world.resource_mut::<Events<LevelCommand>>();
        assert!(saves.drain().any(|c| matches!(c, LevelCommand::Save(p) if p.ends_with("Flat.level.ron"))));

        let leaving = |world: &World| world.resource::<EditorState>().leaving.as_ref().map(|l| l.to().clone());
        let objects = |level: &Level| level.objects.len();
        run(&mut world, C::NewLevel(Template::Empty));
        assert!(matches!(leaving(&world), Some(Leave::New(l)) if objects(&l) == objects(&Level::empty("x"))));
        run(&mut world, C::NewLevel(Template::Demo));
        assert!(matches!(leaving(&world), Some(Leave::New(l)) if objects(&l) == objects(&demo_level())));
        world.insert_resource(nos_engine::project::ProjectSettings::from_ron("(rendering: (new_level_color_levels: 0.0))").unwrap());
        run(&mut world, C::NewLevel(Template::Empty));
        let everywhere = |level: &Level| level.objects.iter().any(|o| matches!(&o.kind, ObjectKind::PostProcessVolume(v) if v.unbound && v.picture.color_levels == Some(0.0)));
        assert!(matches!(leaving(&world), Some(Leave::New(l)) if everywhere(&l)), "the project's colour levels, in an Effect Volume");
        run(&mut world, C::Exit);
        assert!(matches!(leaving(&world), Some(Leave::Exit)));
    }
}
