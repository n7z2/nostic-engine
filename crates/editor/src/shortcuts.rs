//! Keyboard shortcuts: every editor command a key runs, in one table
//! ([`Command`]: its name, its group, when it works, its keys as the editor
//! ships them), and the keys a person set instead ([`Keymap`], in
//! Preferences), read through [`Keymap::chords`] by every part of the editor
//! that runs or shows a shortcut: the menus, the toolbars' tooltips, the
//! viewport, the Scene and Assets panels. Modelled on Unreal's UI commands and
//! Editor Preferences > Keyboard Shortcuts: each command with up to two keys,
//! changed in a box that takes the next keys pressed, a warning when they're
//! another command's that works at the same time, the person choosing.
//!
//! Fixed, as in Unreal (not commands, so not in the table): Esc giving up a
//! key box, a menu, a popup, the eyedropper, a rename or a text box; Enter
//! keeping what's typed; Ctrl or Shift+click adding to the selection, Alt+click
//! choosing the exact mesh, Alt+drag copying; the right mouse button with the
//! wheel while flying, Shift flying faster; a click in the view taking the mouse
//! back while playing.

use std::{collections::BTreeMap, sync::Arc};

use bevy::prelude::*;
use bevy_egui::egui;
use nos_engine::{input_actions::key_code, prelude::DrawMode};
use serde::{Deserialize, Serialize};

use crate::{
    menu::{MenuCommand, Template},
    project_input::{Heard, KeyBox, KeyCapture},
    project_settings::{has_every_word, rows, setting},
    theme::{self, icons},
    viewport::ViewType,
};

// ---------------------------------------------------------------------------
// Chords
// ---------------------------------------------------------------------------

/// A key with the modifiers held with it, e.g. Ctrl+Shift+Z (Unreal: an input
/// chord).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Chord {
    pub key: KeyCode,
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

/// Keys written as a sign rather than their name.
const SIGNS: [(KeyCode, &str); 12] = [
    (KeyCode::Escape, "Esc"),
    (KeyCode::Semicolon, ";"),
    (KeyCode::Backquote, "`"),
    (KeyCode::Equal, "="),
    (KeyCode::Minus, "-"),
    (KeyCode::Comma, ","),
    (KeyCode::Period, "."),
    (KeyCode::Slash, "/"),
    (KeyCode::Backslash, "\\"),
    (KeyCode::BracketLeft, "["),
    (KeyCode::BracketRight, "]"),
    (KeyCode::Quote, "'"),
];

/// Ctrl, Shift, Alt and the Windows key: held with a key, never one alone.
pub fn is_modifier(key: KeyCode) -> bool {
    use KeyCode::*;
    matches!(key, ControlLeft | ControlRight | ShiftLeft | ShiftRight | AltLeft | AltRight | SuperLeft | SuperRight)
}

impl Chord {
    pub const fn key(key: KeyCode) -> Self {
        Self { key, ctrl: false, shift: false, alt: false }
    }

    pub const fn ctrl(key: KeyCode) -> Self {
        Self { ctrl: true, ..Self::key(key) }
    }

    pub const fn shift(self) -> Self {
        Self { shift: true, ..self }
    }

    pub const fn alt(self) -> Self {
        Self { alt: true, ..self }
    }

    /// As menus write it, "Ctrl+Alt+S", "Delete", "Esc", "Alt+Shift+J"; also
    /// how it's kept in `Preferences.ron` ([`Chord::parse`] reads it back).
    pub fn text(self) -> String {
        let key = match SIGNS.iter().find(|(k, _)| *k == self.key) {
            Some((_, sign)) => (*sign).to_owned(),
            None => nos_engine::input_actions::InputKey::Key(self.key).name(),
        };
        let mut text = String::new();
        for (held, name) in [(self.ctrl, "Ctrl+"), (self.alt, "Alt+"), (self.shift, "Shift+")] {
            if held {
                text.push_str(name);
            }
        }
        text + &key
    }

    /// A chord as [`Chord::text`] writes it, any case ("ctrl+shift+z", the
    /// key by the engine's name or its sign); none for anything else.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        // The last part is the key ("Ctrl++" isn't a chord we write: + is "Equal").
        let (modifiers, key) = match text.rsplit_once('+') {
            Some((modifiers, key)) => (modifiers, key),
            None => ("", text),
        };
        let key = key.trim();
        let key = SIGNS.iter().find(|(_, sign)| *sign == key).map(|(k, _)| *k).or_else(|| key_code(key))?;
        if is_modifier(key) {
            return None;
        }
        let mut chord = Self::key(key);
        for modifier in modifiers.split('+').map(str::trim).filter(|m| !m.is_empty()) {
            match modifier.to_ascii_lowercase().as_str() {
                "ctrl" => chord.ctrl = true,
                "shift" => chord.shift = true,
                "alt" => chord.alt = true,
                _ => return None,
            }
        }
        Some(chord)
    }

    /// Its key went down this frame with exactly its modifiers held (so H isn't
    /// Ctrl+H, nor Alt+H, which is the front view; AltGr, which winit gives as the
    /// right Alt alone on Windows, + S isn't Ctrl+Alt+S).
    pub fn pressed(self, keys: &ButtonInput<KeyCode>) -> bool {
        keys.just_pressed(self.key) && self.modifiers_held(keys)
    }

    fn modifiers_held(self, keys: &ButtonInput<KeyCode>) -> bool {
        let held = |l, r| keys.any_pressed([l, r]);
        held(KeyCode::ControlLeft, KeyCode::ControlRight) == self.ctrl
            && held(KeyCode::ShiftLeft, KeyCode::ShiftRight) == self.shift
            && held(KeyCode::AltLeft, KeyCode::AltRight) == self.alt
    }

    /// The keys pressed this frame as a chord: a key that isn't a modifier,
    /// with the modifiers held.
    pub fn just_pressed(keys: &ButtonInput<KeyCode>) -> Option<Self> {
        let key = keys.get_just_pressed().copied().find(|k| !is_modifier(*k) && !matches!(k, KeyCode::Unidentified(_)))?;
        let held = |l, r| keys.any_pressed([l, r]);
        Some(Self {
            key,
            ctrl: held(KeyCode::ControlLeft, KeyCode::ControlRight),
            shift: held(KeyCode::ShiftLeft, KeyCode::ShiftRight),
            alt: held(KeyCode::AltLeft, KeyCode::AltRight),
        })
    }

    /// As egui's input knows it (for panels that take their keys from egui), if
    /// egui has the key.
    pub fn egui(self) -> Option<egui::KeyboardShortcut> {
        let key = bevy_egui::helpers::bevy_to_egui_physical_key(&self.key)?;
        // Ctrl as egui's "command" (Ctrl on Windows), as its own shortcuts are.
        let modifiers = egui::Modifiers { alt: self.alt, ctrl: false, shift: self.shift, mac_cmd: false, command: self.ctrl };
        Some(egui::KeyboardShortcut::new(modifiers, key))
    }
}

// ---------------------------------------------------------------------------
// The table
// ---------------------------------------------------------------------------

/// The ways the viewport camera flies while the right mouse button is held.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Fly {
    Forward,
    Back,
    Left,
    Right,
    Up,
    Down,
}

impl Fly {
    pub const ALL: [Self; 6] = [Self::Forward, Self::Back, Self::Left, Self::Right, Self::Up, Self::Down];
}

/// Everything a key can run in the editor (Unreal: a UI command).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Command {
    /// A line of the menus or the main toolbar.
    Menu(MenuCommand),
    /// The viewport seen from there.
    View(ViewType),
    /// The viewport drawn so.
    DrawMode(DrawMode),
    MoveTool,
    RotateTool,
    ScaleTool,
    /// The transform tools along the world's axes or the object's.
    WorldOrLocal,
    HideEditorShapes,
    /// Show > Navigation on or off.
    ShowNavigation,
    FocusSelected,
    AssetTray,
    Screenshot,
    /// Held, the camera flies that way (right mouse button held).
    Fly(Fly),
    /// While playing: the mouse back to the editor's panels.
    FreeMouse,
}

/// Where the shortcuts are listed in Preferences.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Level,
    Edit,
    Viewport,
    Views,
    DrawModes,
    Flying,
    Windows,
    Build,
    Play,
}

impl Group {
    pub const ALL: [Self; 9] =
        [Self::Level, Self::Edit, Self::Viewport, Self::Views, Self::DrawModes, Self::Flying, Self::Windows, Self::Build, Self::Play];

    pub fn name(self) -> &'static str {
        match self {
            Self::Level => "Level",
            Self::Edit => "Edit",
            Self::Viewport => "Viewport",
            Self::Views => "Views",
            Self::DrawModes => "View Modes",
            Self::Flying => "Flying",
            Self::Windows => "Windows",
            Self::Build => "Build",
            Self::Play => "Play",
        }
    }
}

/// When a command's keys work: two commands may share keys only if they never
/// work at the same time (Unreal: a binding context).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum When {
    Editing,
    /// The right mouse button held in the viewport.
    Flying,
    Playing,
    /// Editing, flying and playing.
    Always,
}

impl When {
    /// Whether keys could run both at once.
    pub fn overlaps(self, other: Self) -> bool {
        self == other || self == Self::Always || other == Self::Always
    }

    pub fn text(self) -> &'static str {
        match self {
            Self::Editing => "while editing",
            Self::Flying => "while flying the camera",
            Self::Playing => "while playing",
            Self::Always => "always",
        }
    }
}

impl Command {
    /// Every command, in the order Preferences lists them.
    pub fn all() -> Vec<Self> {
        use MenuCommand as M;
        let menu = |commands: &[M]| commands.iter().map(|c| Self::Menu(*c)).collect::<Vec<_>>();
        let mut all = menu(&[M::NewLevel(Template::Empty), M::NewLevel(Template::Demo), M::SaveLevel, M::SaveLevelAs, M::SaveData, M::SaveAll, M::Exit]);
        all.extend(menu(&[
            M::Undo,
            M::Redo,
            M::Duplicate,
            M::Delete,
            M::Rename,
            M::SelectAll,
            M::DeselectAll,
            M::InvertSelection,
            M::HideSelected,
            M::ShowAll,
            M::DropToFloor,
        ]));
        all.extend([
            Self::MoveTool,
            Self::RotateTool,
            Self::ScaleTool,
            Self::WorldOrLocal,
            Self::FocusSelected,
            Self::HideEditorShapes,
            Self::ShowNavigation,
            Self::Screenshot,
        ]);
        all.extend(ViewType::ALL.map(Self::View));
        all.extend(DrawMode::ALL.iter().copied().map(Self::DrawMode));
        all.extend(Fly::ALL.map(Self::Fly));
        all.push(Self::AssetTray);
        all.extend(menu(&[
            M::ProjectSettings,
            M::Preferences,
            M::BakeLighting,
            M::CheckLevel,
            M::BuildCpp,
            M::CancelBuild,
            M::HotReload,
            M::NewCppClass,
            M::OpenCppProject,
            M::Play,
            M::Simulate,
            M::Pause,
            M::Step,
            M::Detach,
            M::KeepChanges,
            M::Stop,
            M::ResetGameWindow,
            M::ExportGame,
            M::ExportSettings,
        ]));
        all.push(Self::FreeMouse);
        all
    }

    /// Its name in Preferences and Help.
    pub fn name(self) -> &'static str {
        use MenuCommand as M;
        match self {
            Self::Menu(M::NewLevel(Template::Empty)) => "New Empty Level",
            Self::Menu(M::NewLevel(Template::Demo)) => "New Demo Level",
            Self::Menu(M::SaveLevelAs) => "Save Level As",
            Self::Menu(M::ProjectSettings) => "Project Settings",
            Self::Menu(M::Preferences) => "Preferences",
            Self::Menu(M::Pause) => "Pause or Resume",
            Self::Menu(M::ResetGameWindow) => "Reset Game Window",
            Self::Menu(M::Detach) => "Detach or Back to Player",
            Self::Menu(M::NewCppClass) => "New C++ Class",
            Self::Menu(command) => command.label(),
            Self::View(view) => match view {
                ViewType::Perspective => "Perspective",
                ViewType::Top => "Top",
                ViewType::Bottom => "Bottom",
                ViewType::Left => "Left",
                ViewType::Right => "Right",
                ViewType::Front => "Front",
                ViewType::Back => "Back",
            },
            Self::DrawMode(mode) => mode.name(),
            Self::MoveTool => "Move Tool",
            Self::RotateTool => "Rotate Tool",
            Self::ScaleTool => "Scale Tool",
            Self::WorldOrLocal => "World or Local Axes",
            Self::HideEditorShapes => "Hide Editor Shapes",
            Self::ShowNavigation => "Show Navigation",
            Self::FocusSelected => "Focus Selected",
            Self::AssetTray => "Asset Tray",
            Self::Screenshot => "Screenshot",
            Self::Fly(Fly::Forward) => "Fly Forward",
            Self::Fly(Fly::Back) => "Fly Back",
            Self::Fly(Fly::Left) => "Fly Left",
            Self::Fly(Fly::Right) => "Fly Right",
            Self::Fly(Fly::Up) => "Fly Up",
            Self::Fly(Fly::Down) => "Fly Down",
            Self::FreeMouse => "Free the Mouse",
        }
    }

    pub fn group(self) -> Group {
        use MenuCommand as M;
        match self {
            Self::Menu(M::NewLevel(_) | M::SaveLevel | M::SaveLevelAs | M::SaveData | M::SaveAll | M::Exit) => Group::Level,
            Self::Menu(M::ProjectSettings | M::Preferences | M::ExportSettings) | Self::AssetTray => Group::Windows,
            Self::Menu(M::BakeLighting | M::CheckLevel | M::BuildCpp | M::CancelBuild | M::HotReload | M::NewCppClass | M::OpenCppProject | M::ExportGame) => Group::Build,
            Self::Menu(M::Play | M::Simulate | M::Pause | M::Step | M::Detach | M::KeepChanges | M::Stop | M::ResetGameWindow) | Self::FreeMouse => Group::Play,
            Self::Menu(_) => Group::Edit,
            Self::View(_) => Group::Views,
            Self::DrawMode(_) => Group::DrawModes,
            Self::Fly(_) => Group::Flying,
            Self::MoveTool
            | Self::RotateTool
            | Self::ScaleTool
            | Self::WorldOrLocal
            | Self::HideEditorShapes
            | Self::ShowNavigation
            | Self::FocusSelected
            | Self::Screenshot => Group::Viewport,
        }
    }

    pub fn when(self) -> When {
        match self {
            Self::Menu(MenuCommand::Stop | MenuCommand::Pause | MenuCommand::Step | MenuCommand::Detach | MenuCommand::KeepChanges)
            | Self::FreeMouse => {
                When::Playing
            }
            Self::Fly(_) => When::Flying,
            // While playing too: it waits for play to stop (a build runs at once).
            Self::Screenshot
            | Self::Menu(
                MenuCommand::HotReload
                | MenuCommand::BuildCpp
                | MenuCommand::CancelBuild
                | MenuCommand::NewCppClass
                | MenuCommand::OpenCppProject
                | MenuCommand::SaveData
                | MenuCommand::SaveAll
                | MenuCommand::ExportGame
                | MenuCommand::ExportSettings,
            ) => {
                When::Always
            }
            _ => When::Editing,
        }
    }

    /// The keys the editor ships with, Unreal's where it has the command.
    pub fn defaults(self) -> Vec<Chord> {
        use KeyCode::*;
        use MenuCommand as M;
        let alt = |key| Chord::key(key).alt();
        match self {
            Self::Menu(M::NewLevel(Template::Empty)) => vec![Chord::ctrl(KeyN)],
            Self::Menu(M::SaveLevel) => vec![Chord::ctrl(KeyS)],
            Self::Menu(M::SaveLevelAs) => vec![Chord::ctrl(KeyS).alt()],
            // (Save Level's, while its tab has the keys.)
            Self::Menu(M::SaveData) => vec![],
            Self::Menu(M::SaveAll) => vec![Chord::ctrl(KeyS).shift()],
            Self::Menu(M::Undo) => vec![Chord::ctrl(KeyZ)],
            Self::Menu(M::Redo) => vec![Chord::ctrl(KeyY), Chord::ctrl(KeyZ).shift()],
            Self::Menu(M::Duplicate) => vec![Chord::ctrl(KeyD)],
            Self::Menu(M::Delete) => vec![Chord::key(Delete)],
            Self::Menu(M::BakeLighting) => vec![Chord::ctrl(Semicolon).shift()],
            // Unreal's Live Coding, which builds, then reloads: so Build C++'s.
            // Hot Reload alone (the watcher does it as a library is built) has none.
            Self::Menu(M::BuildCpp) => vec![Chord::ctrl(F11).alt()],
            Self::Menu(M::HotReload | M::CancelBuild) => vec![],
            // Unreal's Map Check has none.
            Self::Menu(M::CheckLevel) => vec![],
            // Unreal has none for them either.
            Self::Menu(M::NewCppClass | M::OpenCppProject) => vec![],
            // Nor for Package Project and Packaging Settings.
            Self::Menu(M::ExportGame | M::ExportSettings) => vec![],
            Self::Menu(M::SelectAll) => vec![Chord::ctrl(KeyA)],
            Self::Menu(M::DeselectAll) => vec![Chord::key(Escape)],
            Self::Menu(M::InvertSelection) => vec![Chord::ctrl(KeyI)],
            Self::Menu(M::Rename) => vec![Chord::key(F2)],
            Self::Menu(M::HideSelected) => vec![Chord::key(KeyH)],
            Self::Menu(M::ShowAll) => vec![Chord::ctrl(KeyH)],
            Self::Menu(M::DropToFloor) => vec![Chord::key(End)],
            Self::Menu(M::Play) => vec![alt(KeyP)],
            Self::Menu(M::Simulate) => vec![alt(KeyS)],
            // While playing only, so not Deselect All's.
            Self::Menu(M::Stop) => vec![Chord::key(Escape)],
            // Unreal's; it has none for its frame step either.
            Self::Menu(M::Pause) => vec![Chord::key(Pause)],
            Self::Menu(M::Step) => vec![],
            // Unreal's, for Eject and Possess.
            Self::Menu(M::Detach) => vec![Chord::key(F8)],
            // Unreal's, for Keep Simulation Changes.
            Self::Menu(M::KeepChanges) => vec![Chord::key(KeyK)],
            Self::Menu(M::NewLevel(Template::Demo) | M::Exit | M::ProjectSettings | M::Preferences | M::ResetGameWindow) => vec![],
            Self::View(ViewType::Perspective) => vec![alt(KeyG)],
            Self::View(ViewType::Top) => vec![alt(KeyJ)],
            Self::View(ViewType::Bottom) => vec![alt(KeyJ).shift()],
            Self::View(ViewType::Front) => vec![alt(KeyH)],
            Self::View(ViewType::Back) => vec![alt(KeyH).shift()],
            Self::View(ViewType::Left) => vec![alt(KeyK)],
            Self::View(ViewType::Right) => vec![alt(KeyK).shift()],
            // Unreal's: Alt+2 wireframe, 3 unlit, 4 lit, 5 (detail lighting
            // there) lit wireframe, 6 lighting only, 7 light complexity.
            Self::DrawMode(mode) => match DRAW_MODES.iter().position(|m| *m == mode) {
                Some(i) => vec![alt([Digit2, Digit3, Digit4, Digit5, Digit6, Digit7][i])],
                None => vec![],
            },
            Self::MoveTool => vec![Chord::key(KeyW)],
            Self::RotateTool => vec![Chord::key(KeyE)],
            Self::ScaleTool => vec![Chord::key(KeyR)],
            Self::WorldOrLocal => vec![Chord::ctrl(Backquote)],
            Self::HideEditorShapes => vec![Chord::key(KeyG)],
            Self::ShowNavigation => vec![Chord::key(KeyP)],
            Self::FocusSelected => vec![Chord::key(KeyF)],
            Self::AssetTray => vec![Chord::ctrl(Space)],
            Self::Screenshot => vec![Chord::key(F12)],
            Self::Fly(Fly::Forward) => vec![Chord::key(KeyW)],
            Self::Fly(Fly::Back) => vec![Chord::key(KeyS)],
            Self::Fly(Fly::Left) => vec![Chord::key(KeyA)],
            Self::Fly(Fly::Right) => vec![Chord::key(KeyD)],
            Self::Fly(Fly::Up) => vec![Chord::key(KeyE)],
            Self::Fly(Fly::Down) => vec![Chord::key(KeyQ)],
            Self::FreeMouse => vec![Chord::key(F1).shift()],
        }
    }

    /// How it's named in `Preferences.ron`: "SaveLevel", "View(Top)", "MoveTool".
    /// Written out, so renaming a variant doesn't lose a person's keys.
    pub fn id(self) -> &'static str {
        use MenuCommand as M;
        match self {
            Self::Menu(M::NewLevel(Template::Empty)) => "NewLevel(Empty)",
            Self::Menu(M::NewLevel(Template::Demo)) => "NewLevel(Demo)",
            Self::Menu(M::SaveLevel) => "SaveLevel",
            Self::Menu(M::SaveLevelAs) => "SaveLevelAs",
            Self::Menu(M::SaveData) => "SaveData",
            Self::Menu(M::SaveAll) => "SaveAll",
            Self::Menu(M::Exit) => "Exit",
            Self::Menu(M::Undo) => "Undo",
            Self::Menu(M::Redo) => "Redo",
            Self::Menu(M::Duplicate) => "Duplicate",
            Self::Menu(M::Delete) => "Delete",
            Self::Menu(M::BakeLighting) => "BakeLighting",
            Self::Menu(M::CheckLevel) => "CheckLevel",
            Self::Menu(M::HotReload) => "HotReload",
            Self::Menu(M::BuildCpp) => "BuildCpp",
            Self::Menu(M::CancelBuild) => "CancelBuild",
            Self::Menu(M::NewCppClass) => "NewCppClass",
            Self::Menu(M::OpenCppProject) => "OpenCppProject",
            Self::Menu(M::SelectAll) => "SelectAll",
            Self::Menu(M::DeselectAll) => "DeselectAll",
            Self::Menu(M::InvertSelection) => "InvertSelection",
            Self::Menu(M::Rename) => "Rename",
            Self::Menu(M::HideSelected) => "HideSelected",
            Self::Menu(M::ShowAll) => "ShowAll",
            Self::Menu(M::DropToFloor) => "DropToFloor",
            Self::Menu(M::Play) => "Play",
            Self::Menu(M::Simulate) => "Simulate",
            Self::Menu(M::Stop) => "Stop",
            Self::Menu(M::Pause) => "Pause",
            Self::Menu(M::Step) => "Step",
            Self::Menu(M::Detach) => "Detach",
            Self::Menu(M::KeepChanges) => "KeepChanges",
            Self::Menu(M::ResetGameWindow) => "ResetGameWindow",
            Self::Menu(M::ProjectSettings) => "ProjectSettings",
            Self::Menu(M::Preferences) => "Preferences",
            Self::Menu(M::ExportGame) => "ExportGame",
            Self::Menu(M::ExportSettings) => "ExportSettings",
            Self::View(ViewType::Perspective) => "View(Perspective)",
            Self::View(ViewType::Top) => "View(Top)",
            Self::View(ViewType::Bottom) => "View(Bottom)",
            Self::View(ViewType::Left) => "View(Left)",
            Self::View(ViewType::Right) => "View(Right)",
            Self::View(ViewType::Front) => "View(Front)",
            Self::View(ViewType::Back) => "View(Back)",
            Self::DrawMode(DrawMode::Lit) => "DrawMode(Lit)",
            Self::DrawMode(DrawMode::Unlit) => "DrawMode(Unlit)",
            Self::DrawMode(DrawMode::Wireframe) => "DrawMode(Wireframe)",
            Self::DrawMode(DrawMode::LitWireframe) => "DrawMode(LitWireframe)",
            Self::DrawMode(DrawMode::LightingOnly) => "DrawMode(LightingOnly)",
            Self::DrawMode(DrawMode::LightComplexity) => "DrawMode(LightComplexity)",
            Self::DrawMode(DrawMode::Collision) => "DrawMode(Collision)",
            Self::DrawMode(DrawMode::VertexColors) => "DrawMode(VertexColors)",
            Self::DrawMode(DrawMode::BakedLighting) => "DrawMode(BakedLighting)",
            Self::DrawMode(DrawMode::LightmapTexels) => "DrawMode(LightmapTexels)",
            Self::MoveTool => "MoveTool",
            Self::RotateTool => "RotateTool",
            Self::ScaleTool => "ScaleTool",
            Self::WorldOrLocal => "WorldOrLocal",
            Self::HideEditorShapes => "HideEditorShapes",
            Self::ShowNavigation => "ShowNavigation",
            Self::FocusSelected => "FocusSelected",
            Self::AssetTray => "AssetTray",
            Self::Screenshot => "Screenshot",
            Self::Fly(Fly::Forward) => "Fly(Forward)",
            Self::Fly(Fly::Back) => "Fly(Back)",
            Self::Fly(Fly::Left) => "Fly(Left)",
            Self::Fly(Fly::Right) => "Fly(Right)",
            Self::Fly(Fly::Up) => "Fly(Up)",
            Self::Fly(Fly::Down) => "Fly(Down)",
            Self::FreeMouse => "FreeMouse",
        }
    }

    /// Panels that take its keys from egui (the Asset Tray's key, Assets' and
    /// Scene's Delete, Duplicate, Rename): only keys egui knows work there.
    pub fn read_by_egui(self) -> bool {
        use MenuCommand as M;
        matches!(self, Self::AssetTray | Self::Menu(M::Delete | M::Duplicate | M::Rename))
    }

    /// Why `chord` can't be this command's keys, if it can't: flying keys are
    /// held alone (Shift flies faster), and a panel reading egui's keys needs
    /// one egui knows.
    pub fn refuses(self, chord: Chord) -> Option<&'static str> {
        if self.when() == When::Flying && (chord.ctrl || chord.shift || chord.alt) {
            return Some("Flying keys are held alone (Shift flies faster), without Ctrl, Shift or Alt.");
        }
        if self.read_by_egui() && chord.egui().is_none() {
            return Some("The Asset Tray, Assets and Scene don't read that key.");
        }
        None
    }

    /// `--preferences-listen "Save Level"`: a command by its name, any case.
    pub fn named(name: &str) -> Option<Self> {
        Self::all().into_iter().find(|c| c.name().eq_ignore_ascii_case(name.trim()))
    }
}

/// The draw modes with a key by default, in the order of their keys.
const DRAW_MODES: [DrawMode; 6] =
    [DrawMode::Wireframe, DrawMode::Unlit, DrawMode::Lit, DrawMode::LitWireframe, DrawMode::LightingOnly, DrawMode::LightComplexity];

/// Most keys a command has (Unreal: a primary and a secondary chord).
pub const KEYS_PER_COMMAND: usize = 2;

// ---------------------------------------------------------------------------
// The person's keys
// ---------------------------------------------------------------------------

/// The keys a person set for commands, kept in `Preferences.ron` by the
/// command's id: only those that differ from the editor's (an empty list: no
/// key at all). A key that can't be read is left out, and so is a command the
/// editor no longer has.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(transparent)]
pub struct Keymap(BTreeMap<String, Vec<String>>);

impl<'de> Deserialize<'de> for Keymap {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let mut saved = BTreeMap::<String, Vec<String>>::deserialize(deserializer)?;
        let known: Vec<&str> = Command::all().into_iter().map(Command::id).collect();
        saved.retain(|id, _| known.contains(&id.as_str()));
        Ok(Self(saved))
    }
}

/// `modifiers` are exactly `chord`'s (egui's "command" is Ctrl on Windows).
fn exactly(modifiers: &egui::Modifiers, chord: Chord) -> bool {
    modifiers.alt == chord.alt && modifiers.shift == chord.shift && (modifiers.ctrl || modifiers.command) == chord.ctrl
}

/// Whether `event` is `chord` going down, with exactly its modifiers.
fn is_chord(event: &egui::Event, chord: Chord) -> bool {
    let Some(wanted) = bevy_egui::helpers::bevy_to_egui_physical_key(&chord.key) else { return false };
    matches!(event, egui::Event::Key { key, pressed: true, modifiers, .. } if *key == wanted && exactly(modifiers, chord))
}

impl Keymap {
    /// The keys that run `command`: the person's, else the editor's. Every
    /// shortcut is read through here.
    pub fn chords(&self, command: Command) -> Vec<Chord> {
        match self.0.get(command.id()) {
            Some(set) => set.iter().filter_map(|text| Chord::parse(text)).collect(),
            None => command.defaults(),
        }
    }

    /// Its first key as menus show it, or "".
    pub fn text(&self, command: Command) -> String {
        self.chords(command).first().map(|c| c.text()).unwrap_or_default()
    }

    /// One of its keys went down this frame with exactly its modifiers.
    pub fn pressed(&self, command: Command, keys: &ButtonInput<KeyCode>) -> bool {
        self.chords(command).iter().any(|c| c.pressed(keys))
    }

    /// One of its keys is held, whatever else is (flying: Shift is faster).
    pub fn held(&self, command: Command, keys: &ButtonInput<KeyCode>) -> bool {
        self.chords(command).iter().any(|c| keys.pressed(c.key))
    }

    /// Takes one of its keys from egui's input, if it was pressed with exactly
    /// its modifiers (for panels that take their keys from egui: the key isn't
    /// typed anywhere else). Not while the right mouse button is held: flying,
    /// the keys are the camera's.
    pub fn consume(&self, command: Command, ctx: &egui::Context) -> bool {
        let chords = self.chords(command);
        ctx.input_mut(|input| {
            if input.pointer.secondary_down() {
                return false;
            }
            let Some(at) = input.events.iter().position(|e| chords.iter().any(|c| is_chord(e, *c))) else { return false };
            input.events.remove(at);
            true
        })
    }

    /// One of its keys was pressed this frame with exactly its modifiers, as
    /// egui saw it (not taken); not while flying, as [`Keymap::consume`].
    pub fn pressed_in(&self, command: Command, ctx: &egui::Context) -> bool {
        let chords = self.chords(command);
        ctx.input(|input| !input.pointer.secondary_down() && input.events.iter().any(|e| chords.iter().any(|c| is_chord(e, *c))))
    }

    /// Gives `command` these keys (the editor's own: forgets the person's).
    pub fn set(&mut self, command: Command, chords: Vec<Chord>) {
        if chords == command.defaults() {
            self.0.remove(command.id());
        } else {
            self.0.insert(command.id().to_owned(), chords.iter().map(|c| c.text()).collect());
        }
    }

    /// Whether the person changed any.
    pub fn is_changed(&self) -> bool {
        !self.0.is_empty()
    }

    /// The command other than `except` that `chord` already runs at a time
    /// `when` overlaps (Unreal's "already used" check), if any.
    pub fn used_by(&self, chord: Chord, when: When, except: Command) -> Option<Command> {
        Command::all()
            .into_iter()
            .filter(|c| *c != except && c.when().overlaps(when))
            .find(|c| self.chords(*c).contains(&chord))
    }
}

fn shared_id() -> egui::Id {
    egui::Id::new("shortcuts keymap")
}

/// Gives the panels drawn with egui the person's keys (`preferences::apply_interface`).
pub fn share(ctx: &egui::Context, keymap: &Keymap) {
    ctx.data_mut(|d| d.insert_temp(shared_id(), Arc::new(keymap.clone())));
}

/// Whether [`share`] was called yet.
pub fn is_shared(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<Arc<Keymap>>(shared_id())).is_some()
}

/// The person's keys, for a panel drawn with egui (the editor's own before
/// [`share`]).
pub fn keymap(ctx: &egui::Context) -> Arc<Keymap> {
    ctx.data(|d| d.get_temp(shared_id())).unwrap_or_default()
}

/// `command`'s first key as menus show it, for a panel drawn with egui.
pub fn text(ctx: &egui::Context, command: Command) -> String {
    keymap(ctx).text(command)
}

/// A tooltip with the command's key after it: "Move (W)", or "Move" with none.
pub fn with_keys(ctx: &egui::Context, tip: &str, command: Command) -> String {
    match text(ctx, command) {
        keys if keys.is_empty() => tip.to_owned(),
        keys => format!("{tip} ({keys})"),
    }
}

/// Help > Editor Controls: the mouse, which is fixed, then each group's keys.
pub fn controls(keymap: &Keymap) -> String {
    let mut lines = vec![
        "Viewport: hold the right mouse button to fly, the wheel while flying = speed, Shift = fast".to_owned(),
        "Wheel: forward and back (top, front… views: zoom)   Right drag in top, front… views: pan".to_owned(),
        "Click: select (Alt+click: exact mesh)   Ctrl or Shift+click: several   Drag over the view: everything in the box".to_owned(),
        "Right-click: a menu, to start playing from that spot (also the menu key or Shift+F10)".to_owned(),
        "Alt+drag a tool: copy   Esc: give up a menu, a rename, a key box   While playing, click the view: the mouse back to the game".to_owned(),
    ];
    for group in Group::ALL {
        let keys: Vec<String> = Command::all()
            .into_iter()
            .filter(|c| c.group() == group)
            .filter_map(|c| {
                let chords: Vec<String> = keymap.chords(c).iter().map(|k| k.text()).collect();
                (!chords.is_empty()).then(|| format!("{} {}", c.name(), chords.join(" / ")))
            })
            .collect();
        if !keys.is_empty() {
            lines.push(format!("{}: {}", group.name(), keys.join(", ")));
        }
    }
    lines.push("Change them in Edit > Preferences > Shortcuts".to_owned());
    lines.join("\n")
}

// ---------------------------------------------------------------------------
// Preferences > Shortcuts
// ---------------------------------------------------------------------------

/// The scope of the page's key boxes ([`KeyCapture`]).
pub const SCOPE: &str = "shortcuts";

/// What a key box of the page takes from what was pressed this frame: Esc gives
/// up, a mouse button too (a click elsewhere), else a key with its modifiers
/// (a modifier alone waits for the key).
pub fn heard(keys: &ButtonInput<KeyCode>, buttons: &ButtonInput<MouseButton>) -> Option<Heard> {
    if keys.just_pressed(KeyCode::Escape) || buttons.get_just_pressed().next().is_some() {
        return Some(Heard::Cancel);
    }
    Chord::just_pressed(keys).map(|c| Heard::Key(c.text()))
}

/// Keys pressed for a box that another command already has: the person
/// chooses to move them here or not (Unreal's warning in its key box); or
/// keys the command can't have (`other` none: [`Command::refuses`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Conflict {
    pub command: Command,
    pub slot: usize,
    pub chord: Chord,
    pub other: Option<Command>,
}

fn conflict_id() -> egui::Id {
    egui::Id::new("shortcuts conflict")
}

fn pressed_id() -> egui::Id {
    egui::Id::new("shortcuts pressed")
}

/// `--preferences-press "Ctrl+D"`: the box waiting takes those keys, as if pressed.
pub fn press(ctx: &egui::Context, chord: &str) {
    ctx.data_mut(|d| d.insert_temp(pressed_id(), chord.to_owned()));
}

/// The keys `--preferences-press` gave, once.
pub fn take_pressed(ctx: &egui::Context) -> Option<String> {
    ctx.data_mut(|d| d.remove_temp::<String>(pressed_id()))
}

/// Whether a key box (Preferences > Shortcuts', Project Settings > Input's)
/// is waiting for keys: the keys pressed are its, no shortcut's.
pub fn is_listening(ctx: &egui::Context) -> bool {
    KeyCapture::load_in(ctx, SCOPE).waiting.is_some() || KeyCapture::load(ctx).waiting.is_some()
}

/// Takes `command`'s keys from egui for a panel, unless a key box waits for
/// keys or something is being typed (the keys are the text box's).
pub fn take_key(ctx: &egui::Context, command: Command) -> bool {
    if is_listening(ctx) || ctx.wants_keyboard_input() {
        return false;
    }
    keymap(ctx).consume(command, ctx)
}

/// `--preferences-listen "Save Level"`: the first box of that command waits
/// for keys once it's drawn.
pub fn ask_to_wait(ctx: &egui::Context, name: &str) {
    crate::project_input::ask_to_wait_in(ctx, SCOPE, name, "");
}

/// Puts `chord` in `slot` of `command`'s keys (after them if there's no
/// such slot), the same keys in its other slot taken away.
pub fn put(keymap: &mut Keymap, command: Command, slot: usize, chord: Chord) {
    let mut chords = keymap.chords(command);
    chords.retain(|c| *c != chord);
    match chords.get_mut(slot) {
        Some(there) => *there = chord,
        None => chords.push(chord),
    }
    chords.truncate(KEYS_PER_COMMAND);
    keymap.set(command, chords);
}

/// What keys pressed for `slot` of `command` do: put there, or, when another
/// command working at the same time has them, a conflict for the person to
/// settle; keys the command can't have, a warning and nothing changed.
pub fn take(keymap: &mut Keymap, command: Command, slot: usize, chord: Chord) -> Option<Conflict> {
    if command.refuses(chord).is_some() {
        return Some(Conflict { command, slot, chord, other: None });
    }
    match keymap.used_by(chord, command.when(), command) {
        Some(other) => Some(Conflict { command, slot, chord, other: Some(other) }),
        None => {
            put(keymap, command, slot, chord);
            None
        }
    }
}

/// "Use Here": the keys taken from the other command and given to this one.
pub fn settle(keymap: &mut Keymap, conflict: Conflict) {
    let Some(other) = conflict.other else { return }; // refused: nothing to settle
    let mut others = keymap.chords(other);
    others.retain(|c| *c != conflict.chord);
    keymap.set(other, others);
    put(keymap, conflict.command, conflict.slot, conflict.chord);
}

/// Whether a command's row is shown while `search` is typed: its name, its
/// group's, its keys, or the page's title.
fn row_matches(keymap: &Keymap, command: Command, search: &str) -> bool {
    let keys: Vec<String> = keymap.chords(command).iter().map(|c| c.text()).collect();
    let mut words = vec!["Shortcuts", command.group().name(), command.name()];
    words.extend(keys.iter().map(String::as_str));
    has_every_word(&words, search)
}

/// Width of a key box.
const BOX_WIDTH: f32 = 130.0;

/// The page: Reset All, then each group's commands, each with two key boxes and
/// an arrow back to the editor's keys; a warning under a row whose new keys are
/// another command's.
pub fn shortcuts_page(ui: &mut egui::Ui, keymap: &mut Keymap, capture: &mut KeyCapture, search: &str) {
    // A warning left from before the window was closed is gone, as the box waiting is.
    let now = ui.ctx().cumulative_pass_nr();
    let kept: Option<(Conflict, u64)> = ui.data(|d| d.get_temp(conflict_id()));
    let mut conflict = kept.filter(|(_, pass)| now <= pass + 2).map(|(c, _)| c);
    let reset = ui.add_enabled(keymap.is_changed(), egui::Button::new(format!("{}  Reset All Shortcuts", icons::ARROW_COUNTER_CLOCKWISE)));
    if reset.on_hover_text("Every command back to the editor's own keys").clicked() {
        *keymap = Keymap::default();
        conflict = None;
    }
    ui.add_space(4.0);
    let all = Command::all();
    let mut shown_any = false;
    for group in Group::ALL {
        let commands: Vec<(usize, Command)> =
            all.iter().copied().enumerate().filter(|(_, c)| c.group() == group && row_matches(keymap, *c, search)).collect();
        if commands.is_empty() {
            continue;
        }
        shown_any = true;
        theme::section(ui, group.name(), |ui| {
            rows(ui, &format!("shortcuts {}", group.name()), |ui| {
                for (index, command) in commands {
                    if capture.asked.as_ref().is_some_and(|(name, _)| name.eq_ignore_ascii_case(command.name())) {
                        capture.asked = None;
                        capture.waiting = Some(KeyBox { context: index, binding: 0 });
                        capture.scroll = true;
                    }
                    let mut chords = keymap.chords(command);
                    let before = chords.clone();
                    let mut heard = None;
                    let hint = format!("{}: works {}.", command.name(), command.when().text());
                    setting(ui, command.name(), &hint, &mut chords, &command.defaults(), |ui, chords| {
                        for slot in 0..KEYS_PER_COMMAND {
                            if let Some(chord) = chord_box(ui, KeyBox { context: index, binding: slot }, chords, capture) {
                                heard = Some((slot, chord));
                            }
                        }
                    });
                    if chords != before {
                        keymap.set(command, chords);
                    }
                    if let Some((slot, chord)) = heard {
                        conflict = take(keymap, command, slot, chord);
                    }
                    if let Some(found) = conflict.filter(|c| c.command == command) {
                        ui.label("");
                        match conflict_line(ui, found) {
                            Some(true) => {
                                settle(keymap, found);
                                conflict = None;
                            }
                            Some(false) => conflict = None,
                            None => {}
                        }
                        ui.end_row();
                    }
                }
            });
        });
    }
    if !shown_any {
        ui.label(egui::RichText::new(format!("No shortcut matches \"{}\".", search.trim())).color(theme::TEXT_DIM));
    }
    ui.data_mut(|d| match conflict {
        Some(conflict) => d.insert_temp(conflict_id(), (conflict, now)),
        None => d.remove::<(Conflict, u64)>(conflict_id()),
    });
}

/// The warning under a row: which command has the keys, Use Here and Cancel;
/// true for Use Here, false for Cancel (keys refused: why, and OK).
fn conflict_line(ui: &mut egui::Ui, conflict: Conflict) -> Option<bool> {
    let mut chosen = None;
    ui.vertical(|ui| {
        let Some(other) = conflict.other else {
            let why = conflict.command.refuses(conflict.chord).unwrap_or_default();
            let text = format!("{}  {} can't be used here. {why}", icons::WARNING, conflict.chord.text());
            ui.label(egui::RichText::new(text).color(theme::WARNING));
            if ui.button("OK").on_hover_text("Keep the keys as they were").clicked() {
                chosen = Some(false);
            }
            return;
        };
        let text = format!("{}  {} is already {}'s ({}).", icons::WARNING, conflict.chord.text(), other.name(), other.group().name());
        ui.label(egui::RichText::new(text).color(theme::WARNING));
        ui.horizontal(|ui| {
            let hint = format!("Take {} off {} and use it here", conflict.chord.text(), other.name());
            if ui.button("Use Here").on_hover_text(hint).clicked() {
                chosen = Some(true);
            }
            if ui.button("Cancel").on_hover_text("Keep the keys as they were").clicked() {
                chosen = Some(false);
            }
        });
    });
    chosen
}

/// A key box: the keys in `slot` of `chords`, "None" if there are none, and a
/// cross taking them away. Clicked, it waits for keys (it holds the keyboard,
/// so no shortcut runs); gives the keys pressed, which the page puts in place.
fn chord_box(ui: &mut egui::Ui, at: KeyBox, chords: &mut Vec<Chord>, capture: &mut KeyCapture) -> Option<Chord> {
    let id = capture.box_id(at);
    let slot = at.binding;
    let mut waiting = capture.waiting == Some(at);
    let mut just_heard = false;
    let mut pressed = None;
    if waiting {
        if let Some(heard) = capture.heard.take() {
            if let Heard::Key(text) = heard {
                pressed = Chord::parse(&text);
            }
            capture.waiting = None;
            waiting = false;
            just_heard = true;
            ui.memory_mut(|m| m.surrender_focus(id));
        }
    }
    let size = egui::vec2(BOX_WIDTH, ui.spacing().interact_size.y);
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    let response = ui.interact(rect, id, egui::Sense::click());
    let chord = chords.get(slot).copied();
    let (text, colour) = match chord {
        _ if waiting => ("Press keys...".to_owned(), theme::ACCENT_LIGHT),
        None => ("None".to_owned(), theme::TEXT_DIM),
        Some(chord) => (chord.text(), theme::TEXT),
    };
    if ui.is_rect_visible(rect) {
        let look = if waiting { &ui.visuals().widgets.open } else { ui.style().interact(&response) };
        let stroke = if waiting { egui::Stroke::new(1.0_f32, theme::ACCENT) } else { look.bg_stroke };
        let painter = ui.painter();
        painter.rect(rect, look.corner_radius, look.weak_bg_fill, stroke, egui::StrokeKind::Inside);
        let pad = ui.spacing().button_padding.x;
        let font = egui::TextStyle::Button.resolve(ui.style());
        let icon_colour = if waiting { theme::ACCENT } else { theme::TEXT_DIM };
        painter.text(egui::pos2(rect.left() + pad, rect.center().y), egui::Align2::LEFT_CENTER, icons::KEYBOARD, font.clone(), icon_colour);
        let left = pad + 20.0;
        let galley = theme::fitted(ui, &text, font, colour, rect.width() - left - pad, 1);
        painter.galley(egui::pos2(rect.left() + left, rect.center().y - galley.size().y / 2.0), galley, colour);
    }
    let response = response.on_hover_text("Click, then press the keys, with Ctrl, Shift or Alt if wanted (Esc keeps these)");
    if response.clicked() && !waiting && !just_heard {
        capture.waiting = Some(at);
        waiting = true;
    }
    if waiting {
        if std::mem::take(&mut capture.scroll) {
            response.scroll_to_me(None);
        }
        capture.drawn = true;
        response.request_focus();
        let all = egui::EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, escape: true };
        ui.memory_mut(|m| m.set_focus_lock_filter(id, all));
    }
    // Greyed out when there's nothing to take away, so the boxes line up.
    let cross = ui.add_enabled_ui(chord.is_some(), |ui| theme::icon_button(ui, icons::X, "No keys here"));
    if cross.inner.clicked() && slot < chords.len() {
        chords.remove(slot);
    }
    pressed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(held: &[KeyCode], pressed: KeyCode) -> ButtonInput<KeyCode> {
        let mut keys = ButtonInput::default();
        for key in held {
            keys.press(*key);
        }
        keys.clear_just_pressed(KeyCode::ControlLeft);
        keys.clear_just_pressed(KeyCode::ShiftLeft);
        keys.clear_just_pressed(KeyCode::AltLeft);
        keys.press(pressed);
        keys
    }

    #[test]
    fn chords_are_written_and_read_back() {
        let chords = [
            (Chord::ctrl(KeyCode::KeyS).alt(), "Ctrl+Alt+S"),
            (Chord::ctrl(KeyCode::Semicolon).shift(), "Ctrl+Shift+;"),
            (Chord::key(KeyCode::KeyJ).alt().shift(), "Alt+Shift+J"),
            (Chord::key(KeyCode::Escape), "Esc"),
            (Chord::key(KeyCode::Delete), "Delete"),
            (Chord::ctrl(KeyCode::Backquote), "Ctrl+`"),
            (Chord::key(KeyCode::Digit2).alt(), "Alt+2"),
            (Chord::key(KeyCode::F12), "F12"),
            (Chord::ctrl(KeyCode::Space), "Ctrl+Space"),
            (Chord::key(KeyCode::Numpad1), "Numpad1"),
        ];
        for (chord, text) in chords {
            assert_eq!(chord.text(), text);
            assert_eq!(Chord::parse(text), Some(chord), "{text}");
        }
        assert_eq!(Chord::parse("ctrl + shift + z"), Some(Chord::ctrl(KeyCode::KeyZ).shift()));
        assert_eq!(Chord::parse("Ctrl+KeyZ"), Some(Chord::ctrl(KeyCode::KeyZ)), "Bevy's name too");
        for wrong in ["", "Ctrl+", "Ctrl", "Hyper+A", "Ctrl+NoSuchKey"] {
            assert_eq!(Chord::parse(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn a_chord_is_its_key_with_exactly_its_modifiers() {
        let undo = Chord::ctrl(KeyCode::KeyZ);
        assert!(undo.pressed(&keys(&[KeyCode::ControlRight], KeyCode::KeyZ)));
        assert!(!undo.pressed(&keys(&[KeyCode::ControlLeft, KeyCode::ShiftLeft], KeyCode::KeyZ)), "that's Redo");
        assert!(!undo.pressed(&keys(&[], KeyCode::KeyZ)));
        // Heard by a key box: the key with what's held, a modifier alone waiting.
        assert_eq!(Chord::just_pressed(&keys(&[KeyCode::ControlLeft], KeyCode::KeyD)), Some(Chord::ctrl(KeyCode::KeyD)));
        assert_eq!(Chord::just_pressed(&keys(&[], KeyCode::ShiftLeft)), None);
        let buttons = ButtonInput::<MouseButton>::default();
        assert_eq!(heard(&keys(&[], KeyCode::Escape), &buttons), Some(Heard::Cancel));
        assert_eq!(heard(&keys(&[KeyCode::AltLeft], KeyCode::KeyP), &buttons), Some(Heard::Key("Alt+P".into())));
        let mut click = ButtonInput::<MouseButton>::default();
        click.press(MouseButton::Left);
        assert_eq!(heard(&ButtonInput::default(), &click), Some(Heard::Cancel), "a click elsewhere gives up");
    }

    #[test]
    fn every_command_is_listed_once_with_a_name_and_an_id() {
        let all = Command::all();
        for (i, command) in all.iter().enumerate() {
            assert!(!all[i + 1..].contains(command), "{command:?} twice");
            assert!(!command.name().is_empty());
            assert_eq!(Command::named(command.name()), Some(*command), "{} names one command", command.name());
            assert!(command.defaults().len() <= KEYS_PER_COMMAND);
        }
        let ids: std::collections::HashSet<&str> = all.iter().map(|c| c.id()).collect();
        assert_eq!(ids.len(), all.len(), "ids are unique");
        for command in MenuCommand::ALL {
            assert!(all.contains(&Command::Menu(command)), "{command:?} can have keys");
        }
        assert_eq!(Command::Menu(MenuCommand::SaveLevel).id(), "SaveLevel");
        assert_eq!(Command::View(ViewType::Top).id(), "View(Top)");
    }

    #[test]
    fn no_two_commands_working_at_once_share_keys_by_default() {
        let keymap = Keymap::default();
        for command in Command::all() {
            for chord in command.defaults() {
                assert_eq!(keymap.used_by(chord, command.when(), command), None, "{} of {}", chord.text(), command.name());
            }
        }
        // Esc: Deselect All while editing, Stop while playing; W: the Move tool,
        // and flying forward with the right mouse button held.
        let esc = Chord::key(KeyCode::Escape);
        assert!(Command::Menu(MenuCommand::DeselectAll).defaults().contains(&esc));
        assert!(Command::Menu(MenuCommand::Stop).defaults().contains(&esc));
        assert_eq!(Command::MoveTool.defaults(), Command::Fly(Fly::Forward).defaults());
        // The screenshot key works always, so it'd clash with any.
        assert_eq!(keymap.used_by(Chord::key(KeyCode::F12), When::Playing, Command::FreeMouse), Some(Command::Screenshot));
    }

    #[test]
    fn a_person_s_keys_replace_the_editors_and_only_they_are_kept() {
        let save = Command::Menu(MenuCommand::SaveLevel);
        let mut keymap = Keymap::default();
        let ctrl_s = keys(&[KeyCode::ControlLeft], KeyCode::KeyS);
        assert!(keymap.pressed(save, &ctrl_s), "the editor's key by default");
        keymap.set(save, vec![Chord::ctrl(KeyCode::KeyS).shift()]);
        assert!(!keymap.pressed(save, &ctrl_s), "the old key no longer");
        assert!(keymap.pressed(save, &keys(&[KeyCode::ControlLeft, KeyCode::ShiftLeft], KeyCode::KeyS)));
        assert_eq!(keymap.text(save), "Ctrl+Shift+S");
        let text = ron::to_string(&keymap).unwrap();
        assert_eq!(text, "{\"SaveLevel\":[\"Ctrl+Shift+S\"]}", "only what differs, by name");
        assert_eq!(ron::from_str::<Keymap>(&text).unwrap(), keymap);
        // Back to the editor's: nothing kept.
        keymap.set(save, save.defaults());
        assert!(!keymap.is_changed());
        // None at all is kept too; a key that can't be read is left out.
        keymap.set(save, vec![]);
        assert_eq!(keymap.text(save), "");
        let read: Keymap = ron::from_str("{\"SaveLevel\":[\"Ctrl+Nonsense\",\"F5\"]}").unwrap();
        assert_eq!(read.chords(save), [Chord::key(KeyCode::F5)]);
        // Held keys for flying: whatever else is held.
        let fly = Command::Fly(Fly::Forward);
        assert!(Keymap::default().held(fly, &keys(&[KeyCode::ShiftLeft], KeyCode::KeyW)));
    }

    #[test]
    fn keys_another_command_has_wait_for_the_person() {
        let mut keymap = Keymap::default();
        let save = Command::Menu(MenuCommand::SaveLevel);
        let duplicate = Command::Menu(MenuCommand::Duplicate);
        let ctrl_d = Chord::ctrl(KeyCode::KeyD);
        let conflict = take(&mut keymap, save, 0, ctrl_d).expect("Duplicate has Ctrl+D");
        assert_eq!((conflict.other, keymap.text(save)), (Some(duplicate), "Ctrl+S".into()), "nothing changed yet");
        settle(&mut keymap, conflict);
        assert_eq!((keymap.text(save), keymap.text(duplicate)), ("Ctrl+D".into(), String::new()), "Use Here moves it");
        // Free keys go straight in, in the second box after the first.
        let redo = Command::Menu(MenuCommand::Redo);
        assert_eq!(take(&mut keymap, save, 1, Chord::key(KeyCode::F5)), None);
        assert_eq!(keymap.chords(save), [ctrl_d, Chord::key(KeyCode::F5)]);
        // The command's own keys in its other box move, not doubled.
        put(&mut keymap, redo, 0, Chord::ctrl(KeyCode::KeyZ).shift());
        assert_eq!(keymap.chords(redo), [Chord::ctrl(KeyCode::KeyZ).shift()]);
        // A key used only while playing is free for an editing command.
        assert_eq!(take(&mut keymap, Command::MoveTool, 0, Chord::key(KeyCode::F1).shift()), None);
    }

    #[test]
    fn every_old_key_runs_its_command_by_default_and_only_it() {
        use KeyCode::*;
        use MenuCommand as M;
        let keymap = Keymap::default();
        // The keys the editor had written in its code before the table, and what they ran.
        let old: Vec<(&[KeyCode], KeyCode, Command)> = vec![
            (&[], KeyW, Command::MoveTool),
            (&[], KeyE, Command::RotateTool),
            (&[], KeyR, Command::ScaleTool),
            (&[], KeyG, Command::HideEditorShapes),
            (&[ControlLeft], Backquote, Command::WorldOrLocal),
            (&[], KeyF, Command::FocusSelected),
            (&[ControlLeft], Space, Command::AssetTray),
            (&[], F12, Command::Screenshot),
            (&[ShiftLeft], F1, Command::FreeMouse),
            (&[AltLeft], KeyG, Command::View(ViewType::Perspective)),
            (&[AltLeft], KeyJ, Command::View(ViewType::Top)),
            (&[AltLeft, ShiftLeft], KeyJ, Command::View(ViewType::Bottom)),
            (&[AltLeft], KeyH, Command::View(ViewType::Front)),
            (&[AltLeft, ShiftLeft], KeyH, Command::View(ViewType::Back)),
            (&[AltLeft], KeyK, Command::View(ViewType::Left)),
            (&[AltLeft, ShiftLeft], KeyK, Command::View(ViewType::Right)),
            (&[AltLeft], Digit2, Command::DrawMode(DrawMode::Wireframe)),
            (&[AltLeft], Digit3, Command::DrawMode(DrawMode::Unlit)),
            (&[AltLeft], Digit4, Command::DrawMode(DrawMode::Lit)),
            (&[AltLeft], Digit5, Command::DrawMode(DrawMode::LitWireframe)),
            (&[AltLeft], Digit6, Command::DrawMode(DrawMode::LightingOnly)),
            (&[AltLeft], Digit7, Command::DrawMode(DrawMode::LightComplexity)),
            (&[ControlLeft], KeyS, Command::Menu(M::SaveLevel)),
            (&[], KeyH, Command::Menu(M::HideSelected)),
            (&[ControlLeft], KeyH, Command::Menu(M::ShowAll)),
            (&[], End, Command::Menu(M::DropToFloor)),
            (&[], F2, Command::Menu(M::Rename)),
            (&[], Delete, Command::Menu(M::Delete)),
            (&[ControlLeft], KeyD, Command::Menu(M::Duplicate)),
        ];
        for (held, key, command) in old {
            let pressed = keys(held, key);
            let running: Vec<Command> = Command::all().into_iter().filter(|c| c.when().overlaps(command.when()) && keymap.pressed(*c, &pressed)).collect();
            assert_eq!(running, [command], "{held:?} {key:?}");
        }
        // Held while flying: W A S D, E Q.
        for (key, way) in [(KeyW, Fly::Forward), (KeyS, Fly::Back), (KeyA, Fly::Left), (KeyD, Fly::Right), (KeyE, Fly::Up), (KeyQ, Fly::Down)] {
            assert!(keymap.held(Command::Fly(way), &keys(&[], key)), "{key:?}");
        }
        // A changed key works and the old one doesn't.
        let mut changed = Keymap::default();
        changed.set(Command::MoveTool, vec![Chord::key(KeyT)]);
        assert!(changed.pressed(Command::MoveTool, &keys(&[], KeyT)));
        assert!(!changed.pressed(Command::MoveTool, &keys(&[], KeyW)));
        changed.set(Command::Fly(Fly::Forward), vec![Chord::key(ArrowUp)]);
        assert!(changed.held(Command::Fly(Fly::Forward), &keys(&[], ArrowUp)));
        assert!(!changed.held(Command::Fly(Fly::Forward), &keys(&[], KeyW)));
    }

    #[test]
    fn some_keys_are_refused_and_unknown_commands_forgotten() {
        let mut keymap = Keymap::default();
        // Flying keys are held alone; Shift+W would show but plain W fly.
        let fly = Command::Fly(Fly::Forward);
        let refused = take(&mut keymap, fly, 0, Chord::key(KeyCode::KeyW).shift()).expect("refused");
        assert_eq!(refused.other, None);
        assert!(fly.refuses(refused.chord).is_some());
        assert_eq!(keymap.chords(fly), fly.defaults(), "nothing changed");
        assert_eq!(take(&mut keymap, fly, 0, Chord::key(KeyCode::ArrowUp)), None);
        // The Asset Tray's key is read from egui, which has no Print Screen.
        let print = Chord::key(KeyCode::PrintScreen);
        assert!(take(&mut keymap, Command::AssetTray, 0, print).is_some_and(|c| c.other.is_none()));
        assert_eq!(take(&mut keymap, Command::MoveTool, 0, print), None, "read from Bevy: fine");
        // A command the editor no longer has is forgotten when read.
        let read: Keymap = ron::from_str("{\"Teleport\":[\"F5\"]}").unwrap();
        assert!(!read.is_changed());
        // Ids are fixed strings.
        assert_eq!(Command::DrawMode(DrawMode::Wireframe).id(), "DrawMode(Wireframe)");
        assert_eq!(Command::Fly(Fly::Down).id(), "Fly(Down)");
        assert_eq!(Command::Menu(MenuCommand::NewLevel(Template::Empty)).id(), "NewLevel(Empty)");
    }

    /// One egui frame with `events`, `before` run first (as the dock does), then
    /// a text box drawn, focused when `typing`.
    fn egui_frame(ctx: &egui::Context, events: Vec<egui::Event>, typing: bool, before: impl FnOnce(&egui::Context) -> bool) -> bool {
        let mut result = false;
        let mut before = Some(before);
        let _ = ctx.run(egui::RawInput { events, ..default() }, |ctx| {
            result = (before.take().unwrap())(ctx);
            egui::CentralPanel::default().show(ctx, |ui| {
                let mut text = String::new();
                let field = ui.text_edit_singleline(&mut text);
                if typing {
                    field.request_focus();
                }
            });
        });
        result
    }

    fn egui_key(key: egui::Key, modifiers: egui::Modifiers) -> egui::Event {
        egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }
    }

    #[test]
    fn egui_keys_need_exactly_their_modifiers_and_wait_while_typing() {
        let ctx = egui::Context::default();
        let mut keymap = Keymap::default();
        keymap.set(Command::AssetTray, vec![Chord::key(KeyCode::KeyT)]);
        share(&ctx, &keymap);
        let tray = |ctx: &egui::Context| take_key(ctx, Command::AssetTray);
        let t = || vec![egui_key(egui::Key::T, egui::Modifiers::NONE)];
        assert!(egui_frame(&ctx, t(), false, tray), "T opens the tray");
        assert!(!egui_frame(&ctx, vec![egui_key(egui::Key::T, egui::Modifiers::SHIFT)], false, tray), "Shift+T isn't T");
        // Typing: T is the text box's.
        egui_frame(&ctx, vec![], true, |_| false);
        assert!(!egui_frame(&ctx, t(), true, tray), "not while typing");
        // The editor's own Ctrl+Space: not Ctrl+Shift+Space.
        let ctx = egui::Context::default();
        let space = |modifiers| vec![egui_key(egui::Key::Space, modifiers)];
        assert!(egui_frame(&ctx, space(egui::Modifiers::COMMAND), false, tray));
        assert!(!egui_frame(&ctx, space(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT), false, tray));
        // Read without taking: Rename's F2, not Ctrl+F2.
        let rename = |ctx: &egui::Context| Keymap::default().pressed_in(Command::Menu(MenuCommand::Rename), ctx);
        assert!(egui_frame(&ctx, vec![egui_key(egui::Key::F2, egui::Modifiers::NONE)], false, rename));
        assert!(!egui_frame(&ctx, vec![egui_key(egui::Key::F2, egui::Modifiers::COMMAND)], false, rename));
        // Flying (the right mouse button held): the keys are the camera's.
        let ctx = egui::Context::default();
        let at = egui::pos2(10.0, 10.0);
        let right = egui::Event::PointerButton { pos: at, button: egui::PointerButton::Secondary, pressed: true, modifiers: egui::Modifiers::NONE };
        egui_frame(&ctx, vec![egui::Event::PointerMoved(at), right], false, |_| false);
        assert!(!egui_frame(&ctx, space(egui::Modifiers::COMMAND), false, tray), "not while flying");
    }

    #[test]
    fn help_lists_the_persons_keys() {
        let mut keymap = Keymap::default();
        let text = controls(&keymap);
        assert!(text.contains("Move Tool W") && text.contains("Redo Ctrl+Y / Ctrl+Shift+Z"), "{text}");
        keymap.set(Command::MoveTool, vec![Chord::key(KeyCode::KeyT)]);
        assert!(controls(&keymap).contains("Move Tool T"));
    }

    /// The page's texts and the keymap after drawing it with `events` (two
    /// frames: the second with the events).
    fn draw(keymap: &mut Keymap, capture_at: Option<KeyBox>, heard: Option<Heard>, search: &str) -> String {
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let mut texts = String::new();
        for frame in 0..2 {
            let output = ctx.run(egui::RawInput::default(), |ctx| {
                let mut capture = KeyCapture::load_in(ctx, SCOPE);
                if frame == 0 {
                    capture.waiting = capture_at;
                } else {
                    capture.heard = heard.clone();
                }
                egui::CentralPanel::default().show(ctx, |ui| {
                    egui::ScrollArea::vertical().max_height(f32::INFINITY).show(ui, |ui| shortcuts_page(ui, keymap, &mut capture, search))
                });
                capture.store(ctx);
            });
            texts = output
                .shapes
                .iter()
                .filter_map(|clipped| match &clipped.shape {
                    egui::Shape::Text(text) => Some(text.galley.text().to_owned()),
                    _ => None,
                })
                .collect::<Vec<_>>()
                .join("\n");
        }
        texts
    }

    #[test]
    fn the_page_lists_commands_and_a_box_takes_keys() {
        let mut keymap = Keymap::default();
        let texts = draw(&mut keymap, None, None, "");
        for shown in ["Reset All Shortcuts", "LEVEL", "Save Level", "Ctrl+S", "Move Tool"] {
            assert!(texts.to_uppercase().contains(&shown.to_uppercase()), "{shown}: {texts}");
        }
        assert_eq!(keymap, Keymap::default(), "drawing changes nothing");
        // Searched: by name or keys.
        let found = draw(&mut keymap, None, None, "ctrl+d");
        assert!(found.contains("Duplicate") && !found.contains("Save Level"), "{found}");
        assert!(draw(&mut keymap, None, None, "teleport").contains("No shortcut matches"));
        // The first box of Save Level waits, then takes Ctrl+Shift+X.
        let save = Command::Menu(MenuCommand::SaveLevel);
        let at = KeyBox { context: Command::all().iter().position(|c| *c == save).unwrap(), binding: 0 };
        let waiting = draw(&mut keymap, Some(at), None, "save");
        assert!(waiting.contains("Press keys..."), "{waiting}");
        draw(&mut keymap, Some(at), Some(Heard::Key("Ctrl+Shift+X".into())), "save");
        assert_eq!(keymap.text(save), "Ctrl+Shift+X");
        // Esc keeps them.
        draw(&mut keymap, Some(at), Some(Heard::Cancel), "save");
        assert_eq!(keymap.text(save), "Ctrl+Shift+X");
        // Another's keys: the warning, nothing changed until the person chooses.
        let warned = draw(&mut keymap, Some(at), Some(Heard::Key("Ctrl+D".into())), "save");
        assert!(warned.contains("Ctrl+D is already Duplicate's (Edit).") && warned.contains("Use Here"), "{warned}");
        assert_eq!(keymap.text(save), "Ctrl+Shift+X");
    }
}
