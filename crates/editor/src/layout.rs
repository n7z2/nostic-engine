//! The editor's layout, working as Unreal's: every panel is a tab that can be
//! dragged into another tab stack, docked beside one, floated in its own window
//! and closed, and **Window** opens it again where it was. **Window > Load Layout >
//! Default Layout** puts everything back. Where the panels are by default is our
//! own (rule 15): Scene on the left, the viewport in the middle, Properties on the
//! right with Level Settings beside it, the Asset Tray along the bottom.
//!
//! The layout is the user's own editor setting, kept like Unreal's
//! `EditorLayout.ini` in the project's `.editor/` folder (never in the level or
//! `project.ron`): read at start, written when it changes. As Unreal's, it
//! carries a version ([`LAYOUT_VERSION`]): a file from before the default layout
//! changed opens in the new default once, and is the user's again from then on.
//!
//! The tabs are drawn by [`egui_dock`]; each tab's contents are the panel's own
//! system, run with the tab's `Ui` ([`ui_dock`]).

use std::{collections::BTreeMap, path::{Path, PathBuf}};

use bevy::{
    ecs::{entity_disabling::Disabled, system::SystemState},
    prelude::*,
};
use bevy_egui::{egui, EguiContexts};
use egui_dock::{DockArea, DockState, Node, NodeIndex, Split, SurfaceIndex, TabIndex, TabViewer, Tree};
use serde::{Deserialize, Serialize};

use crate::{
    theme::{self, icons},
    ui::EditorState,
};

/// A panel of the editor, shown as a tab. Layouts saved before the panels got
/// their own names (rule 15) used Unreal's: those names still read as these.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Serialize, Deserialize)]
pub enum EditorTab {
    Viewport,
    /// The asset browser docked as a tab (Unreal's Content Browser).
    #[serde(alias = "ContentBrowser")] // old name
    Assets,
    /// The selected objects' settings (Unreal's Details).
    #[serde(alias = "Details")] // old name
    Properties,
    /// The tree of the level's objects (Unreal's Outliner).
    #[serde(alias = "Outliner")] // old name
    Scene,
    /// The level-wide settings (Unreal's World Settings).
    #[serde(alias = "WorldSettings")] // old name
    LevelSettings,
    /// A sequence's tracks and keys (Unreal's Sequencer).
    #[serde(alias = "Sequencer")] // old name
    Timeline,
    /// The game's own settings (Edit > Project Settings), in a window of its
    /// own; not a panel of the Window menu, as in Unreal.
    ProjectSettings,
    /// The person's own settings for the editor (Edit > Preferences; Unreal's
    /// Editor Preferences), in a window of its own as Project Settings.
    Preferences,
    /// The open data files' settings (Unreal: a data asset's editor).
    DataAsset,
    /// The open data tables: their rows in a grid, the chosen row's settings under it
    /// (Unreal: the Data Table editor).
    DataTable,
    /// The open curves: their channels drawn on a graph, the chosen key's settings beside
    /// it (Unreal: the Curve Editor of a curve asset).
    Curve,
    /// The open physics materials: their friction, bounciness and surface type (Unreal: a
    /// Physical Material's editor).
    PhysicsMaterial,
    /// How the file of the asset chosen in Assets is read (Unreal: the import settings in
    /// an asset's editor).
    ImportSettings,
    /// The open models, with their settings and points (Unreal: the Static Mesh Editor).
    Model,
    /// The open textures, with their settings and copies (Unreal: the Texture Editor).
    Texture,
    /// The open sounds, with their wave, settings and loop region (Unreal: the Sound Wave
    /// editor).
    Sound,
    /// The open Animation States files, with their preview (Unreal: the Animation Blueprint
    /// editor).
    AnimationStates,
    /// The open materials, with their preview (Unreal: the Material Editor).
    Material,
    /// The open particle systems: their emitters, settings and a preview playing them
    /// (Unreal: the Niagara editor).
    ParticleSystem,
    /// The errors and warnings of the last build of the game's C++, and what
    /// it said (Unreal's Message Log).
    Messages,
    /// What the engine, the editor and the game said, and the console's command
    /// line (Unreal's Output Log).
    Console,
    /// The last seconds' frames, and what one's time went on (Unreal Insights,
    /// simply).
    Profiler,
}

impl EditorTab {
    /// Every tab, in the order of the Window menu.
    pub const ALL: [Self; 20] = [
        Self::Viewport,
        Self::Assets,
        Self::Properties,
        Self::Scene,
        Self::LevelSettings,
        Self::DataAsset,
        Self::DataTable,
        Self::Curve,
        Self::PhysicsMaterial,
        Self::ImportSettings,
        Self::Model,
        Self::Texture,
        Self::Sound,
        Self::AnimationStates,
        Self::Material,
        Self::ParticleSystem,
        Self::Timeline,
        Self::Messages,
        Self::Console,
        Self::Profiler,
    ];

    /// Every tab: [`Self::ALL`] and the windows opened from a menu.
    pub const EVERY: [Self; 22] = [
        Self::Viewport,
        Self::Assets,
        Self::Properties,
        Self::Scene,
        Self::LevelSettings,
        Self::DataAsset,
        Self::DataTable,
        Self::Curve,
        Self::PhysicsMaterial,
        Self::ImportSettings,
        Self::Model,
        Self::Texture,
        Self::Sound,
        Self::AnimationStates,
        Self::Material,
        Self::ParticleSystem,
        Self::Timeline,
        Self::Messages,
        Self::Console,
        Self::Profiler,
        Self::ProjectSettings,
        Self::Preferences,
    ];

    /// Its name on the tab and in the Window menu (rule 15's names).
    pub fn title(self) -> &'static str {
        match self {
            Self::Viewport => "Viewport",
            Self::Assets => "Assets",
            Self::Properties => "Properties",
            Self::Scene => "Scene",
            Self::LevelSettings => "Level Settings",
            Self::Timeline => "Timeline",
            Self::ProjectSettings => "Project Settings",
            Self::Preferences => "Preferences",
            Self::DataAsset => "Data File",
            Self::DataTable => "Data Table",
            Self::Curve => "Curve",
            Self::PhysicsMaterial => "Physics Material",
            Self::ImportSettings => "Import Settings",
            Self::Model => "Model",
            Self::Texture => "Texture",
            Self::Sound => "Sound",
            Self::AnimationStates => "Animation States",
            Self::Material => "Material",
            Self::ParticleSystem => "Particle System",
            Self::Messages => "Messages",
            Self::Console => "Console",
            Self::Profiler => "Profiler",
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Self::Viewport => icons::MONITOR,
            Self::Assets => icons::FOLDERS,
            Self::Properties => icons::SLIDERS_HORIZONTAL,
            Self::Scene => icons::TREE_STRUCTURE,
            Self::LevelSettings => icons::GLOBE_HEMISPHERE_WEST,
            Self::Timeline => icons::FILM_STRIP,
            Self::ProjectSettings => icons::GEAR_SIX,
            Self::Preferences => icons::USER_GEAR,
            Self::DataAsset => icons::IDENTIFICATION_CARD,
            Self::DataTable => icons::TABLE,
            Self::Curve => icons::BEZIER_CURVE,
            Self::PhysicsMaterial => icons::BASKETBALL,
            Self::ImportSettings => icons::SLIDERS,
            Self::Model => icons::CUBE,
            Self::Texture => icons::IMAGE,
            Self::Sound => icons::WAVEFORM,
            Self::AnimationStates => icons::PERSON_SIMPLE_WALK,
            Self::Material => icons::PALETTE,
            Self::ParticleSystem => icons::SPARKLE,
            Self::Messages => icons::LIST_BULLETS,
            Self::Console => icons::TERMINAL_WINDOW,
            Self::Profiler => icons::CHART_BAR,
        }
    }

    /// The size of its window when it floats for the first time: a settings
    /// window is wider, for its list of sections beside the settings.
    fn float_size(self) -> egui::Vec2 {
        match self {
            Self::ProjectSettings => egui::vec2(760.0, 540.0),
            Self::Preferences => egui::vec2(720.0, 480.0),
            Self::Model | Self::Texture | Self::Sound | Self::AnimationStates | Self::Material | Self::ParticleSystem | Self::DataTable | Self::Curve => egui::vec2(900.0, 560.0),
            // The bars and the rows of a frame want the room.
            Self::Profiler => egui::vec2(900.0, 640.0),
            _ => FLOAT_SIZE,
        }
    }

    /// The tab named `name`: its title ("Level Settings", "Scene"), or that
    /// without spaces ("levelsettings"), any case.
    pub fn from_name(name: &str) -> Option<Self> {
        let squash = |s: &str| s.chars().filter(|c| c.is_alphabetic()).collect::<String>().to_lowercase();
        let wanted = squash(name);
        Self::EVERY.into_iter().find(|tab| squash(tab.title()) == wanted)
    }
}

/// Which side of the tabs it was beside a tab sat on.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
enum Side {
    Left,
    Right,
    Above,
    Below,
}

impl Side {
    fn split(self) -> Split {
        match self {
            Self::Left => Split::Left,
            Self::Right => Split::Right,
            Self::Above => Split::Above,
            Self::Below => Split::Below,
        }
    }
}

/// Where a closed tab goes back to when opened again: the place Unreal's tab
/// manager keeps for it.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
enum Home {
    /// In the same tab stack as these.
    With(Vec<EditorTab>),
    /// Split off beside the stacks holding these, on `side`; `fraction` is the
    /// share of the left or top part, as it was.
    Beside { tabs: Vec<EditorTab>, side: Side, fraction: f32 },
    /// Alone in a window of its own, here on the screen (if it was drawn).
    Floating { rect: Option<egui::Rect> },
}

/// Where a floated tab's window appears when nothing says where.
const FLOAT_AT: egui::Pos2 = egui::pos2(480.0, 140.0);
const FLOAT_SIZE: egui::Vec2 = egui::vec2(380.0, 520.0);

/// The default layout's version, saved in the user's layout file (Unreal: the
/// version in a layout's name, `LevelEditor_Layout_v1.x`, in `EditorLayout.ini`).
/// Raised when the default layout changes, so a file saved before opens in the
/// new default once.
/// 0: files from before it was saved (Unreal's places: Outliner top right).
/// 1: our own (Scene left, Properties right, Level Settings beside it).
pub const LAYOUT_VERSION: u32 = 1;

/// The editor's tabs and where they are.
#[derive(Resource, Clone, Serialize, Deserialize)]
pub struct EditorLayout {
    /// The default layout it was made from ([`LAYOUT_VERSION`]).
    #[serde(default)]
    version: u32,
    dock: DockState<EditorTab>,
    /// For each tab, where it was last: where the Window menu opens it again.
    #[serde(default)]
    homes: BTreeMap<EditorTab, Home>,
    /// The Content Drawer is up. Never saved: it closes when it loses focus.
    #[serde(skip)]
    drawer: bool,
    /// Where the status bar's Content Drawer button is (a click there isn't a
    /// click outside the drawer).
    #[serde(skip)]
    drawer_button: Option<egui::Rect>,
    /// When the mouse left the drawer (auto-hide waits a moment).
    #[serde(skip)]
    away_since: Option<f64>,
    /// The docked Content Browser was hidden with Ctrl+Space: it comes back in
    /// its place with the next one.
    #[serde(default)]
    browser_hidden: bool,
    /// The user's drawer settings, kept with the layout.
    #[serde(default)]
    pub drawer_settings: DrawerSettings,
    /// Just brought to the front: its title is scrolled into sight where its stack's
    /// titles don't fit.
    #[serde(skip)]
    revealing: Option<EditorTab>,
}

/// How the user likes the Content Drawer (saved in their layout file).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DrawerSettings {
    /// Down as soon as the mouse leaves it (after [`AUTO_HIDE_GRACE`]).
    pub auto_hide: bool,
    /// Its size in points, if the user dragged its edges; else the default.
    pub height: Option<f32>,
    pub width: Option<f32>,
}

/// The default layout's shares of the window's width: Scene's, and the
/// viewport's of what's right of Scene.
const SCENE_SHARE: f32 = 0.16;
const VIEWPORT_SHARE: f32 = 0.72;

impl Default for EditorLayout {
    /// Our default layout (rule 15): Scene on the left, full height beside the
    /// viewport; Properties on the right, full height, with Level Settings as a
    /// tab beside it. Assets is the Asset Tray along the bottom (Ctrl+Space)
    /// until docked; the Timeline opens under the viewport when a sequence is
    /// opened.
    fn default() -> Self {
        let mut dock = DockState::new(vec![EditorTab::Viewport]);
        let tree = dock.main_surface_mut();
        tree.split_right(NodeIndex::root(), VIEWPORT_SHARE, vec![EditorTab::Properties, EditorTab::LevelSettings]);
        tree.split_left(NodeIndex::root(), SCENE_SHARE, vec![EditorTab::Scene]);
        // Nothing is focused until clicked.
        let mut layout = Self {
            version: LAYOUT_VERSION,
            dock,
            homes: BTreeMap::new(),
            drawer: false,
            drawer_button: None,
            away_since: None,
            browser_hidden: false,
            drawer_settings: DrawerSettings::default(),
            revealing: None,
        };
        layout.remember_homes();
        layout
    }
}

/// Where a tab goes that has never been open and isn't in the default layout:
/// Assets, the Timeline, Messages, the Console and the Profiler in one stack under the
/// viewport (between Scene and Properties, which stay full height), as Unreal docks them.
fn first_homes(tab: EditorTab) -> Vec<Home> {
    let under_viewport = Home::Beside { tabs: vec![EditorTab::Viewport], side: Side::Below, fraction: 0.7 };
    match tab {
        EditorTab::Assets => vec![Home::With(vec![EditorTab::Timeline, EditorTab::Messages, EditorTab::Console, EditorTab::Profiler]), under_viewport],
        EditorTab::Timeline => vec![Home::With(vec![EditorTab::Assets, EditorTab::Messages, EditorTab::Console, EditorTab::Profiler]), under_viewport],
        // Settings, as Properties': beside it.
        EditorTab::DataAsset | EditorTab::ImportSettings | EditorTab::PhysicsMaterial => vec![Home::With(vec![EditorTab::Properties, EditorTab::LevelSettings])],
        // A picture with its settings beside it needs the room, as does a grid of rows.
        EditorTab::Model | EditorTab::Texture | EditorTab::Sound | EditorTab::AnimationStates | EditorTab::Material | EditorTab::ParticleSystem | EditorTab::DataTable | EditorTab::Curve => {
            vec![Home::With(vec![EditorTab::Viewport])]
        }
        // Under the viewport too, as Unreal docks its Message Log.
        EditorTab::Messages => vec![Home::With(vec![EditorTab::Assets, EditorTab::Timeline, EditorTab::Console, EditorTab::Profiler]), under_viewport],
        // Under the viewport too, as Unreal docks its Output Log.
        EditorTab::Console => vec![Home::With(vec![EditorTab::Assets, EditorTab::Timeline, EditorTab::Messages, EditorTab::Profiler]), under_viewport],
        // With the Console: the bars want the width.
        EditorTab::Profiler => vec![Home::With(vec![EditorTab::Console, EditorTab::Messages, EditorTab::Assets, EditorTab::Timeline]), under_viewport],
        _ => Vec::new(),
    }
}

impl EditorLayout {
    /// The user's layout file for this project (Unreal: `EditorLayout.ini`).
    pub fn file() -> PathBuf {
        crate::ui::editor_dir().join("EditorLayout.ron")
    }

    /// The layout saved in `path`, if it's there and makes sense.
    pub fn load(path: &Path) -> Option<Self> {
        Self::from_ron(&std::fs::read_to_string(path).ok()?)
    }

    /// The layout saved as `text`; one saved before the default layout last
    /// changed gives the new default (keeping the user's Asset Tray settings),
    /// which is saved with the new version, so this happens once.
    pub fn from_ron(text: &str) -> Option<Self> {
        let mut layout: Self = ron::from_str(text).ok()?;
        // Each tab at most once, else it isn't ours.
        let mut seen = Vec::new();
        for (_, tab) in layout.dock.iter_all_tabs() {
            if seen.contains(tab) {
                return None;
            }
            seen.push(*tab);
        }
        if layout.version < LAYOUT_VERSION {
            let settings = layout.drawer_settings;
            layout = Self::default();
            layout.drawer_settings = settings;
        }
        layout.remember_homes();
        Some(layout)
    }

    pub fn to_ron(&self) -> String {
        ron::ser::to_string(self).unwrap_or_default()
    }

    /// Whether `tab` is in the layout, behind another one of its stack.
    pub fn is_hidden(&self, tab: EditorTab) -> bool {
        let Some((surface, node, at)) = self.dock.find_tab(&tab) else { return false };
        matches!(&self.dock[surface][node], Node::Leaf { active, .. } if *active != at)
    }

    /// Whether `tab` is in the layout (behind another tab too).
    pub fn is_open(&self, tab: EditorTab) -> bool {
        self.dock.find_tab(&tab).is_some()
    }

    /// The tabs in the layout, in no order.
    #[cfg(test)]
    pub fn open_tabs(&self) -> Vec<EditorTab> {
        self.dock.iter_all_tabs().map(|(_, tab)| *tab).collect()
    }

    /// Whether `tab` is shown: open and the one in front in its stack.
    #[cfg(test)]
    pub fn is_in_front(&self, tab: EditorTab) -> bool {
        let Some((surface, node, index)) = self.dock.find_tab(&tab) else { return false };
        match &self.dock[surface][node] {
            Node::Leaf { active, .. } => *active == index,
            _ => false,
        }
    }

    /// Whether `tab` is in its own floating window.
    #[cfg(test)]
    pub fn is_floating(&self, tab: EditorTab) -> bool {
        self.dock.find_tab(&tab).is_some_and(|(surface, ..)| !surface.is_main())
    }

    /// The tabs in the same stack as `tab`, itself included.
    pub fn stack_of(&self, tab: EditorTab) -> Vec<EditorTab> {
        let Some((surface, node, _)) = self.dock.find_tab(&tab) else { return Vec::new() };
        self.dock[surface][node].tabs().map(<[EditorTab]>::to_vec).unwrap_or_default()
    }

    /// Shows `tab`, as Unreal's Window menu does: brought to the front if it's
    /// open; else back where it was when it closed (in its old stack, or split
    /// off beside the panels it was next to); else in a window of its own.
    pub fn open(&mut self, tab: EditorTab) {
        if let Some((surface, node, index)) = self.dock.find_tab(&tab) {
            self.bring_to_front(surface, node, index);
            return;
        }
        if tab == EditorTab::Assets {
            self.drawer = false; // docked now
            self.browser_hidden = false;
        }
        let remembered = self.homes.get(&tab).cloned().or_else(|| Self::default().homes.get(&tab).cloned());
        for home in remembered.into_iter().chain(first_homes(tab)) {
            let placed = match home {
                Home::With(tabs) => self.put_with(tab, &tabs),
                Home::Beside { tabs, side, fraction } => self.put_beside(tab, &tabs, side, fraction),
                Home::Floating { rect } => {
                    match rect {
                        Some(rect) => self.float_in(tab, rect),
                        None => self.float_new(tab, FLOAT_AT),
                    }
                    true
                }
            };
            if placed {
                return;
            }
        }
        if self.dock.main_surface().is_empty() {
            self.dock.push_to_first_leaf(tab);
        } else {
            self.float_new(tab, FLOAT_AT);
        }
    }

    /// Takes `tab` out of the layout; the Window menu opens it again.
    pub fn close(&mut self, tab: EditorTab) {
        self.remember_homes();
        if let Some(found) = self.dock.find_tab(&tab) {
            self.dock.remove_tab(found);
        }
    }

    /// Whether the Content Drawer is up (never while the Content Browser is docked).
    pub fn is_drawer_open(&self) -> bool {
        self.drawer && self.dock.find_tab(&EditorTab::Assets).is_none()
    }

    /// Ctrl+Space and the status bar's Content Drawer button (the user's
    /// choice): the Content Browser shown or hidden, every time. Docked, its tab
    /// is hidden and comes back in its place; else the drawer goes up or down.
    pub fn content_drawer(&mut self) {
        if self.dock.find_tab(&EditorTab::Assets).is_some() {
            self.close(EditorTab::Assets);
            self.browser_hidden = true;
        } else if self.browser_hidden {
            self.open(EditorTab::Assets);
        } else {
            self.drawer = !self.drawer;
            self.away_since = None;
        }
    }

    /// Window > Load Layout > Default Layout: the tabs as in [`Self::default`];
    /// the user's Asset Tray settings stay.
    pub fn reset(&mut self) {
        let settings = self.drawer_settings;
        *self = Self::default();
        self.drawer_settings = settings;
    }

    /// Shows the Content Browser, wherever it is: its tab if docked (or hidden
    /// with Ctrl+Space), else the drawer.
    pub fn show_content_browser(&mut self) {
        if self.dock.find_tab(&EditorTab::Assets).is_some() || self.browser_hidden {
            self.open(EditorTab::Assets);
        } else {
            self.drawer = true;
        }
    }

    pub fn close_drawer(&mut self) {
        self.drawer = false;
        self.away_since = None;
    }

    /// The drawer's Dock in Layout: the Content Browser becomes a tab (under
    /// the viewport, or where it was docked last).
    pub fn dock_drawer(&mut self) {
        self.open(EditorTab::Assets);
    }

    /// Where the status bar drew the Content Drawer button this frame.
    pub fn set_drawer_button(&mut self, rect: egui::Rect) {
        self.drawer_button = Some(rect);
    }

    /// Moves `tab` into a window of its own (as dragging it out of its stack).
    pub fn float(&mut self, tab: EditorTab) {
        self.remember_homes();
        if let Some(found) = self.dock.find_tab(&tab) {
            if self.stack_of(tab).len() == 1 && !found.0.is_main() {
                return; // already alone in a window
            }
            self.dock.remove_tab(found);
        }
        self.float_new(tab, FLOAT_AT);
    }

    /// A window of its own for `tab`, exactly at `rect` (where it was).
    fn float_in(&mut self, tab: EditorTab, rect: egui::Rect) {
        let surface = self.dock.add_window(vec![tab]);
        if let Some(window) = self.dock.get_window_state_mut(surface) {
            window.set_position(rect.min).set_size(rect.size());
        }
    }

    fn float_new(&mut self, tab: EditorTab, at: egui::Pos2) {
        // Each new window a little lower and right than the last.
        let windows = self.dock.iter_surfaces().filter(|s| matches!(s, egui_dock::Surface::Window(..))).count();
        let at = at + egui::vec2(32.0, 32.0) * windows as f32;
        let surface = self.dock.add_window(vec![tab]);
        if let Some(window) = self.dock.get_window_state_mut(surface) {
            window.set_position(at).set_size(tab.float_size());
        }
    }

    fn bring_to_front(&mut self, surface: SurfaceIndex, node: NodeIndex, index: TabIndex) {
        self.dock.set_active_tab((surface, node, index));
        self.dock.set_focused_node_and_surface((surface, node));
        self.revealing = self.dock[surface][node].tabs().and_then(|tabs| tabs.get(index.0)).copied();
    }

    /// Scrolls the titles of `tab`'s stack so that its own, drawn at `at`, is in sight.
    fn scroll_to_title(&mut self, tab: EditorTab, at: egui::Rect) {
        let Some((surface, node, _)) = self.dock.find_tab(&tab) else { return };
        if let Node::Leaf { rect, scroll, .. } = &mut self.dock[surface][node] {
            *scroll += (rect.left() - at.left()).max(0.0) - (at.right() - rect.right()).max(0.0);
        }
    }

    fn put_with(&mut self, tab: EditorTab, with: &[EditorTab]) -> bool {
        let Some((surface, node, _)) = with.iter().find_map(|t| self.dock.find_tab(t)) else { return false };
        let tree = &mut self.dock[surface];
        tree[node].append_tab(tab);
        let index = TabIndex(tree[node].tabs_count() - 1);
        self.bring_to_front(surface, node, index);
        true
    }

    fn put_beside(&mut self, tab: EditorTab, beside: &[EditorTab], side: Side, fraction: f32) -> bool {
        let Some((surface, mut node, _)) = beside.iter().find_map(|t| self.dock.find_tab(t)) else { return false };
        let tree = &self.dock[surface];
        // The biggest part of the tree that holds only those tabs: what was
        // beside it before it closed.
        while let Some(parent) = node.parent() {
            if subtree_tabs(tree, parent).iter().all(|t| beside.contains(t)) {
                node = parent;
            } else {
                break;
            }
        }
        let [_, new] = self.dock.split((surface, node), side.split(), 0.5, Node::leaf(tab));
        if let Node::Horizontal { fraction: f, .. } | Node::Vertical { fraction: f, .. } = &mut self.dock[surface][node] {
            *f = fraction.clamp(0.05, 0.95);
        }
        self.bring_to_front(surface, new, TabIndex(0));
        true
    }

    /// Notes where every open tab is, for opening it there again after it closes.
    pub fn remember_homes(&mut self) {
        let mut found = Vec::new();
        for surface in self.dock.iter_surfaces() {
            let Some(tree) = surface.node_tree() else { continue };
            // A window's place on the screen, once it has been drawn.
            let window = match surface {
                egui_dock::Surface::Window(_, state) => Some(Some(state.rect()).filter(|r| r.is_positive())),
                _ => None,
            };
            for (i, node) in tree.iter().enumerate() {
                let Some(tabs) = node.tabs() else { continue };
                for tab in tabs {
                    let others: Vec<EditorTab> = tabs.iter().copied().filter(|t| t != tab).collect();
                    if !others.is_empty() {
                        found.push((*tab, Home::With(others)));
                    } else if let Some(home) = beside_home(tree, NodeIndex(i)) {
                        found.push((*tab, home));
                    } else if let Some(rect) = window {
                        found.push((*tab, Home::Floating { rect }));
                    }
                }
            }
        }
        self.homes.extend(found);
    }
}

/// Where a tab alone in its stack sits: beside the other half of the split above it.
fn beside_home(tree: &Tree<EditorTab>, node: NodeIndex) -> Option<Home> {
    let parent = node.parent()?;
    let (fraction, across) = match &tree[parent] {
        Node::Horizontal { fraction, .. } => (*fraction, true),
        Node::Vertical { fraction, .. } => (*fraction, false),
        _ => return None,
    };
    let (other, side) = match (node.is_left(), across) {
        (true, true) => (parent.right(), Side::Left),
        (false, true) => (parent.left(), Side::Right),
        (true, false) => (parent.right(), Side::Above),
        (false, false) => (parent.left(), Side::Below),
    };
    let tabs = subtree_tabs(tree, other);
    (!tabs.is_empty()).then_some(Home::Beside { tabs, side, fraction })
}

/// Every tab in the part of `tree` under `node`.
fn subtree_tabs(tree: &Tree<EditorTab>, node: NodeIndex) -> Vec<EditorTab> {
    let Some(here) = tree.iter().nth(node.0) else { return Vec::new() };
    match here {
        Node::Leaf { tabs, .. } => tabs.clone(),
        Node::Horizontal { .. } | Node::Vertical { .. } => {
            let mut tabs = subtree_tabs(tree, node.left());
            tabs.extend(subtree_tabs(tree, node.right()));
            tabs
        }
        Node::Empty => Vec::new(),
    }
}

// ---------------------------------------------------------------------------
// The Window menu
// ---------------------------------------------------------------------------

/// The Window menu, as Unreal's: every panel (open or not, opening it shows
/// it), then Load Layout.
pub fn window_menu(ui: &mut egui::Ui, layout: &mut EditorLayout) {
    ui.set_min_width(230.0);
    theme::menu_heading(ui, "PANELS");
    for tab in EditorTab::ALL {
        if theme::menu_row(ui, tab.icon(), tab.title(), "", true).clicked() {
            layout.open(tab);
        }
    }
    ui.separator();
    theme::menu_heading(ui, "LAYOUT");
    theme::submenu(ui, icons::LAYOUT, "Load Layout", |ui| {
        if theme::menu_row(ui, "", "Default Layout", "", true).clicked() {
            layout.reset();
        }
    });
}

// ---------------------------------------------------------------------------
// Drawing the tabs
// ---------------------------------------------------------------------------

/// Draws every open tab where the layout puts it.
pub fn ui_dock(world: &mut World, contexts: &mut SystemState<EguiContexts>) {
    let Some(ctx) = contexts.get_mut(world).try_ctx_mut().cloned() else { return };
    // Drop what was despawned from the selection, whichever panels are open, and
    // what the game destroyed (put aside for Stop to bring back).
    let all = world.resource::<EditorState>().selected.all().to_vec();
    let alive: Vec<Entity> = all.iter().copied().filter(|e| world.get_entity(*e).is_ok_and(|e| !e.contains::<Disabled>())).collect();
    let mut state = world.resource_mut::<EditorState>();
    if alive != all {
        state.selected.set(alive);
    }
    let asked = state.open_tab.take();
    let reveal = state.content.take_show_request();
    state.viewport_hovered = false;

    world.resource_scope(|world, mut layout: Mut<EditorLayout>| draw_layout(&ctx, world, &mut layout, asked, reveal));
}

/// The panels where the layout puts them and the Asset Tray, after what was
/// asked for: a tab to open, Assets shown for a file just made (`reveal`).
fn draw_layout(ctx: &egui::Context, world: &mut World, layout: &mut Mut<EditorLayout>, asked: Option<EditorTab>, reveal: bool) {
    // The person's keys (Preferences > Shortcuts), taken from egui so they aren't typed.
    if crate::shortcuts::take_key(ctx, crate::shortcuts::Command::AssetTray) {
        layout.content_drawer();
    }
    if let Some(tab) = asked {
        layout.open(tab);
    }
    // A file just made (Save as asset, Duplicate): shown, as Unreal syncs
    // the Content Browser to it.
    if reveal {
        layout.show_content_browser();
    }
    layout.remember_homes();
    // Our words, set each frame: a saved layout carries egui_dock's own.
    set_tab_menu_words(&mut layout.bypass_change_detection().dock);
    // Between the toolbar and the status bar: where the drawer slides up.
    let area = ctx.available_rect();
    // The dark gaps between and around the rounded panels.
    ctx.layer_painter(egui::LayerId::background()).rect_filled(area, 0.0, theme::BG_DARKEST);
    // The panels end where the Asset Tray starts (and scroll), instead of
    // going on under it.
    let tray = tray_up(ctx, layout);
    if tray > 0.0 {
        let height = tray_space(area, &layout.drawer_settings, tray);
        egui::TopBottomPanel::bottom("asset_tray_space")
            .exact_height(height)
            .frame(egui::Frame::NONE)
            .show_separator_line(false)
            .resizable(false)
            .show(ctx, |_| {});
    }
    let revealing = layout.bypass_change_detection().revealing.take();
    let short = short_titled(ctx, &layout.dock);
    let mut tabs = Tabs { world, shown: Vec::new(), revealing, revealed_at: None, short };
    DockArea::new(&mut layout.bypass_change_detection().dock)
        .id(egui::Id::new("editor_dock"))
        .style(dock_style(&ctx.style()))
        .show_close_buttons(true)
        .show_add_buttons(false)
        .tab_context_menus(true)
        .show_leaf_close_all_buttons(false)
        .show_leaf_collapse_buttons(false)
        .show(ctx, &mut tabs);
    plain_pointer_over_tabs(ctx, &layout.dock);
    let (mut shown, revealed_at) = (tabs.shown, tabs.revealed_at);
    if let Some((tab, at)) = revealing.zip(revealed_at) {
        layout.bypass_change_detection().scroll_to_title(tab, at);
    }
    if content_drawer(ctx, world, layout, area, tray) {
        shown.push(EditorTab::Assets);
    }
    // Closed (not only behind another tab): what the Timeline's sequence moved goes back.
    if asked != Some(EditorTab::Timeline) && layout.dock.find_tab(&EditorTab::Timeline).is_none() {
        crate::timeline::closed(world);
    }
    after_tabs(world, &shown);
}

/// Room a tab takes beside its title: egui_dock's spacing either side and its close button.
const TAB_ROOM: f32 = 2.0 * 8.0 + 24.0;

/// The tabs shown by their icon alone, named when hovered: those behind another in a stack
/// whose titles don't fit its width as it was last drawn (Unreal's tabs shrink when
/// there's no room), so the one in front and its neighbours stay readable instead of the
/// row scrolling out of sight.
fn short_titled(ctx: &egui::Context, dock: &DockState<EditorTab>) -> Vec<EditorTab> {
    let font = egui::TextStyle::Button.resolve(&ctx.style());
    let width = |text: String| ctx.fonts(|fonts| fonts.layout_no_wrap(text, font.clone(), egui::Color32::WHITE).size().x) + TAB_ROOM;
    let mut short = Vec::new();
    for (_, node) in dock.iter_all_nodes() {
        let Node::Leaf { rect, tabs, active, .. } = node else { continue };
        if !rect.is_positive() || tabs.len() < 2 {
            continue;
        }
        let wanted: f32 = tabs.iter().map(|tab| width(full_title(*tab, false))).sum();
        if wanted > rect.width() {
            short.extend(tabs.iter().enumerate().filter(|(at, _)| *at != active.0).map(|(_, tab)| *tab));
        }
    }
    short
}

/// A tab's title: its icon and name, with a `*` if it has unsaved changes.
fn full_title(tab: EditorTab, unsaved: bool) -> String {
    format!("{}  {}{}", tab.icon(), tab.title(), if unsaved { "*" } else { "" })
}

/// A tab shows the plain pointer, as the editor's buttons do and Unreal's tabs:
/// the move cursor only once it's dragged. egui_dock gives every tab a grabbing
/// hand, which Windows shows as its move cursor. Only over the tab bars: what's
/// dragged inside a panel (a list item's handle, a colour) keeps its hand.
fn plain_pointer_over_tabs<Tab>(ctx: &egui::Context, dock: &DockState<Tab>) {
    let Some(pointer) = ctx.pointer_hover_pos() else { return };
    let over_tabs = dock.iter_all_nodes().any(|(_, node)| match node {
        Node::Leaf { rect, viewport, .. } => rect.contains(pointer) && pointer.y < viewport.top(),
        _ => false,
    });
    if over_tabs {
        ctx.output_mut(|output| {
            if output.cursor_icon == egui::CursorIcon::Grab {
                output.cursor_icon = egui::CursorIcon::Default;
            }
        });
    }
}

/// The tab's right-click menu: Close Tab as Unreal's, and Undock (egui_dock's
/// "Eject" means something else in Unreal: F8 while playing).
fn set_tab_menu_words(dock: &mut DockState<EditorTab>) {
    let words = &mut dock.translations.tab_context_menu;
    if words.close_button != "Close Tab" || words.eject_button != "Undock" {
        words.close_button = "Close Tab".into();
        words.eject_button = "Undock".into();
    }
}

/// Play starts, or something is put in the level: the Viewport comes before a tab in its
/// stack that hides it (Model, Texture, Sound). One that was closed stays so.
pub fn viewport_to_front(mut state: ResMut<EditorState>, layout: Res<EditorLayout>) {
    if layout.is_hidden(EditorTab::Viewport) {
        state.open_tab = Some(EditorTab::Viewport);
    }
}

/// What a panel that wasn't drawn this frame mustn't keep: the Content
/// Browser's keys, and the viewport's mouse position (else a click in another
/// panel would press the game widget last under the mouse in the viewport).
fn after_tabs(world: &mut World, shown: &[EditorTab]) {
    if !shown.contains(&EditorTab::Assets) {
        world.resource_mut::<EditorState>().content.lose_keys();
    }
    // Opened this frame (a double click in Assets, a picker's button), its tab shows from
    // the next one on, and has the keys already.
    let mut state = world.resource_mut::<EditorState>();
    if !shown.contains(&EditorTab::DataAsset) && state.open_tab != Some(EditorTab::DataAsset) {
        state.data.not_drawn();
    }
    if !shown.contains(&EditorTab::DataTable) && state.open_tab != Some(EditorTab::DataTable) {
        state.data.tables.not_drawn();
    }
    if !shown.contains(&EditorTab::Curve) && state.open_tab != Some(EditorTab::Curve) {
        state.data.curves.not_drawn();
    }
    if !shown.contains(&EditorTab::PhysicsMaterial) && state.open_tab != Some(EditorTab::PhysicsMaterial) {
        state.data.physics_materials.not_drawn();
    }
    let opened = state.open_tab;
    if !shown.contains(&EditorTab::ImportSettings) && opened != Some(EditorTab::ImportSettings) {
        crate::import_settings::not_drawn(world);
    }
    if !shown.contains(&EditorTab::Model) && opened != Some(EditorTab::Model) {
        crate::model_tab::not_drawn(world);
    }
    if !shown.contains(&EditorTab::Texture) && opened != Some(EditorTab::Texture) {
        crate::texture_tab::not_drawn(world);
    }
    if !shown.contains(&EditorTab::Sound) && opened != Some(EditorTab::Sound) {
        crate::sound_tab::not_drawn(world);
    }
    if !shown.contains(&EditorTab::AnimationStates) && opened != Some(EditorTab::AnimationStates) {
        crate::states_tab::not_drawn(world);
    }
    if !shown.contains(&EditorTab::Material) && opened != Some(EditorTab::Material) {
        crate::material_tab::not_drawn(world);
    }
    if !shown.contains(&EditorTab::ParticleSystem) && opened != Some(EditorTab::ParticleSystem) {
        crate::particle_tab::not_drawn(world);
    }
    if !shown.contains(&EditorTab::Timeline) && opened != Some(EditorTab::Timeline) {
        crate::timeline::not_drawn(world);
    }
    if !shown.contains(&EditorTab::Viewport) {
        if let Some(mut cursor) = world.get_resource_mut::<nos_engine::widget::PictureCursor>() {
            cursor.set_if_neq(nos_engine::widget::PictureCursor::At(None));
        }
    }
}

/// Runs a panel's system in a tab.
struct Tabs<'w> {
    world: &'w mut World,
    /// The tabs drawn this frame.
    shown: Vec<EditorTab>,
    /// The tab whose title is to be in sight, and where that was drawn.
    revealing: Option<EditorTab>,
    revealed_at: Option<egui::Rect>,
    /// Those shown by their icon alone, for want of room ([`short_titled`]).
    short: Vec<EditorTab>,
}

/// Runs a panel's system (`fn(InMut<egui::Ui>, ...)`) with the tab's `Ui`.
macro_rules! run_panel {
    ($world:expr, $ui:expr, $system:path) => {
        if let Err(e) = $world.run_system_cached_with($system, $ui) {
            warn_once!("A panel couldn't be drawn: {e}");
        }
    };
}

impl TabViewer for Tabs<'_> {
    type Tab = EditorTab;

    fn title(&mut self, tab: &mut EditorTab) -> egui::WidgetText {
        let data = &self.world.resource::<EditorState>().data;
        let unsaved = match tab {
            EditorTab::DataAsset => data.has_unsaved(),
            EditorTab::DataTable => data.tables.has_unsaved(),
            EditorTab::Curve => data.curves.has_unsaved(),
            EditorTab::PhysicsMaterial => data.physics_materials.has_unsaved(),
            _ => false,
        };
        match self.short.contains(tab) {
            true => format!("{}{}", tab.icon(), if unsaved { "*" } else { "" }).into(),
            false => full_title(*tab, unsaved).into(),
        }
    }

    fn id(&mut self, tab: &mut EditorTab) -> egui::Id {
        egui::Id::new(("editor_tab", *tab))
    }

    fn ui(&mut self, ui: &mut egui::Ui, tab: &mut EditorTab) {
        self.shown.push(*tab);
        match tab {
            EditorTab::Viewport => {
                run_panel!(self.world, ui, crate::viewport::ui_viewport_toolbar);
                run_panel!(self.world, ui, crate::ui::ui_viewport);
            }
            EditorTab::Scene => run_panel!(self.world, ui, crate::outliner::ui_outliner),
            EditorTab::Properties => crate::details::details_tab(ui, self.world),
            EditorTab::LevelSettings => crate::details::world_settings_tab(ui, self.world),
            EditorTab::DataAsset => crate::data_assets::data_tab(ui, self.world),
            EditorTab::DataTable => crate::table_tab::table_tab(ui, self.world),
            EditorTab::Curve => crate::curve_tab::curve_tab(ui, self.world),
            EditorTab::PhysicsMaterial => crate::physics_material_tab::physics_material_tab(ui, self.world),
            EditorTab::ImportSettings => crate::import_settings::import_settings_tab(ui, self.world),
            EditorTab::Model => crate::model_tab::model_tab(ui, self.world),
            EditorTab::Texture => crate::texture_tab::texture_tab(ui, self.world),
            EditorTab::Sound => crate::sound_tab::sound_tab(ui, self.world),
            EditorTab::AnimationStates => crate::states_tab::states_tab(ui, self.world),
            EditorTab::Material => crate::material_tab::material_tab(ui, self.world),
            EditorTab::ParticleSystem => crate::particle_tab::particle_tab(ui, self.world),
            EditorTab::Assets => run_panel!(self.world, ui, crate::ui::ui_content_browser),
            EditorTab::Timeline => crate::timeline::timeline_tab(ui, self.world),
            EditorTab::ProjectSettings => run_panel!(self.world, ui, crate::project_settings::ui_project_settings),
            EditorTab::Preferences => run_panel!(self.world, ui, crate::preferences::ui_preferences),
            EditorTab::Messages => run_panel!(self.world, ui, crate::messages_tab::ui_messages),
            EditorTab::Console => crate::console_tab::console_tab(ui, self.world),
            EditorTab::Profiler => crate::profiler_tab::profiler_tab(ui, self.world),
        }
        crate::data_assets::lose_keys_to(ui, &mut self.world.resource_mut::<EditorState>(), *tab);
    }

    fn on_tab_button(&mut self, tab: &mut EditorTab, response: &egui::Response) {
        if self.revealing == Some(*tab) {
            self.revealed_at = Some(response.rect);
        }
        // Shown by its icon alone: its name by the mouse.
        if self.short.contains(tab) {
            response.clone().on_hover_text(tab.title());
        }
    }

    fn scroll_bars(&self, _tab: &EditorTab) -> [bool; 2] {
        [false, false] // the panels scroll by themselves
    }

    fn tab_style_override(&self, tab: &EditorTab, global: &egui_dock::TabStyle) -> Option<egui_dock::TabStyle> {
        // The picture goes to the tab's edges.
        (*tab == EditorTab::Viewport).then(|| {
            let mut style = global.clone();
            style.tab_body.inner_margin = egui::Margin::ZERO;
            style
        })
    }
}

// ---------------------------------------------------------------------------
// The Content Drawer
// ---------------------------------------------------------------------------

/// How much of the space between the toolbar and the status bar the drawer
/// takes until the user drags its edges.
const DRAWER_SHARE: f32 = 0.42;
/// The smallest the drawer can be dragged to.
const DRAWER_MIN: egui::Vec2 = egui::vec2(420.0, 160.0);
/// How long the mouse may be away before an auto-hiding drawer goes down, and
/// how far past its edges still counts as on it (so crossing an edge doesn't
/// make it flicker).
const AUTO_HIDE_GRACE: f64 = 0.35;
const AUTO_HIDE_MARGIN: f32 = 16.0;
/// How thick the edges that resize it are.
const EDGE: f32 = 6.0;

/// The drawer's size in `area` (between the toolbar and the status bar): the
/// user's, else the default; never smaller than [`DRAWER_MIN`] nor bigger than
/// `area`, so it stays on screen when the window shrinks.
fn drawer_size(area: egui::Rect, settings: &DrawerSettings) -> egui::Vec2 {
    let wanted = egui::vec2(
        settings.width.unwrap_or(area.width()),
        settings.height.unwrap_or(area.height() * DRAWER_SHARE),
    );
    let max = area.size();
    egui::vec2(wanted.x.max(DRAWER_MIN.x).min(max.x), wanted.y.max(DRAWER_MIN.y).min(max.y))
}

/// Where the drawer is when `shown` (0 down, 1 up) of it has slid up out of
/// the status bar: from the left of `area` (where the Content Drawer button
/// is), its bottom on the status bar.
fn drawer_rect(area: egui::Rect, settings: &DrawerSettings, shown: f32) -> egui::Rect {
    let size = drawer_size(area, settings);
    let top = area.bottom() - size.y * shown.clamp(0.0, 1.0);
    egui::Rect::from_min_size(egui::pos2(area.left(), top), size)
}

/// How much of the tray is up this frame (0 down, 1 up), sliding when it goes
/// up or down. Once Assets is docked as a tab it's down at once: both show the
/// same widgets, which can only be drawn once in a frame (egui stops the
/// program otherwise, in a build with debug checks).
fn tray_up(ctx: &egui::Context, layout: &EditorLayout) -> f32 {
    let docked = layout.dock.find_tab(&EditorTab::Assets).is_some();
    let seconds = if docked { 0.0 } else { 0.12 };
    ctx.animate_bool_with_time(egui::Id::new("content_drawer_up"), layout.is_drawer_open(), seconds)
}

/// How much of the bottom of `area` the tray takes when `shown` (0 down, 1 up)
/// of it is up: the panels above end there.
fn tray_space(area: egui::Rect, settings: &DrawerSettings, shown: f32) -> f32 {
    area.bottom() - drawer_rect(area, settings, shown).top()
}

/// The part of the drawer that's drawn, and the only part that takes clicks:
/// what has slid up above the status bar.
fn drawer_shown_rect(area: egui::Rect, settings: &DrawerSettings, shown: f32) -> egui::Rect {
    drawer_rect(area, settings, shown).intersect(area)
}

/// The drawer's size after its top edge (`top`) or right edge was dragged by `delta`.
fn resized(area: egui::Rect, settings: &DrawerSettings, top: bool, delta: egui::Vec2) -> DrawerSettings {
    let size = drawer_size(area, settings);
    let mut new = *settings;
    if top {
        new.height = Some(size.y - delta.y);
    } else {
        new.width = Some(size.x + delta.x);
    }
    let size = drawer_size(area, &new);
    new.height = new.height.map(|_| size.y);
    new.width = new.width.map(|_| size.x);
    new
}

/// Whether a press at `at` takes the focus away from the drawer at `drawer`:
/// a press anywhere else (the panels, a floating tab's window, the rest of the
/// status bar), but not on the Content Drawer button (it closes the drawer
/// itself) or on the menus and windows over everything (Foreground: the
/// drawer's own right-click menus, Rename, Delete Assets).
fn press_closes_drawer(at: egui::Pos2, drawer: egui::Rect, button: Option<egui::Rect>, layer: Option<egui::LayerId>) -> bool {
    let over_menu = layer.is_some_and(|l| matches!(l.order, egui::Order::Foreground | egui::Order::Tooltip));
    !over_menu && !drawer.contains(at) && !button.is_some_and(|b| b.contains(at))
}

/// What keeps an auto-hiding drawer up: the mouse on it, and what it's doing
/// even when the mouse has gone (typing in its search box, its Rename or Delete
/// Assets window, dragging its edge or an asset out of it).
#[derive(Clone, Copy, Debug, Default)]
struct DrawerUse {
    /// The mouse on it or near its edges, or not over the window at all.
    mouse_near: bool,
    /// The mouse on a menu or window over everything (its own right-click menu).
    over_menu: bool,
    /// The keyboard is in it: a text box in it has the focus.
    typing: bool,
    /// Its Content Browser has a window open (Rename, New folder, Delete Assets).
    window_open: bool,
    resizing: bool,
    /// An asset dragged out of it (which puts it down by itself).
    dragging: bool,
}

impl DrawerUse {
    fn in_use(&self) -> bool {
        self.mouse_near || self.over_menu || self.typing || self.window_open || self.resizing || self.dragging
    }
}

/// Whether the widget with the keyboard focus is on `layer`.
fn keys_on_layer(ctx: &egui::Context, layer: egui::LayerId) -> bool {
    let focused = ctx.memory(|m| m.focused());
    focused.and_then(|id| ctx.read_response(id)).is_some_and(|r| r.layer_id == layer)
}

/// Auto-hide, one frame: `away_since` is when the drawer stopped being used
/// (see [`DrawerUse`]), kept while it stays unused; true when that's long
/// enough for it to go down.
fn auto_hide(away_since: &mut Option<f64>, now: f64, on_it: bool) -> bool {
    if on_it {
        *away_since = None;
        return false;
    }
    let since = *away_since.get_or_insert(now);
    now - since >= AUTO_HIDE_GRACE - 1e-6 // whatever rounding the clock's sum has
}

/// The Content Drawer, as Unreal 5's: the Content Browser sliding up over the
/// bottom of the editor from the status bar, gone when something else is
/// clicked or an asset is dragged out of it (to drop it in the level), with
/// **Dock in Layout** to keep it as a tab. The user's choices on top: an
/// Auto-hide box (down when the mouse leaves it), and edges to drag for its
/// height and width. `shown` of it is up ([`tray_up`], as the panels were drawn).
/// Whether it was drawn.
fn content_drawer(ctx: &egui::Context, world: &mut World, layout: &mut EditorLayout, area: egui::Rect, shown: f32) -> bool {
    let open = layout.is_drawer_open();
    if shown <= 0.0 {
        layout.away_since = None;
        return false;
    }
    let mut settings = layout.drawer_settings;
    let full = drawer_rect(area, &settings, 1.0);
    let rect = drawer_rect(area, &settings, shown);
    let visible = drawer_shown_rect(area, &settings, shown);
    let mut dock = false;
    let mut resizing = false;
    // Over the panels and floating tabs; under menus and the Content
    // Browser's own windows (Foreground). Clickable only where it's drawn, and
    // not at all while going down.
    egui::Area::new(egui::Id::new("content_drawer"))
        .order(egui::Order::Middle)
        .fixed_pos(visible.min)
        .constrain(false)
        .interactable(open)
        .show(ctx, |ui| {
            ui.set_min_size(visible.size());
            ui.set_max_size(visible.size());
            ui.set_clip_rect(visible);
            let painter = ui.painter();
            painter.rect_filled(rect, 0.0, ui.visuals().panel_fill);
            painter.hline(rect.x_range(), rect.top(), egui::Stroke::new(1.0_f32, theme::BG_HOVER));
            painter.vline(rect.right(), rect.y_range(), egui::Stroke::new(1.0_f32, theme::BG_HOVER));
            let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink2(egui::vec2(8.0, 6.0))));
            inner.set_clip_rect(visible);
            inner.horizontal(|ui| {
                ui.label(egui::RichText::new(format!("{}  Asset Tray", icons::FOLDERS)).strong());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let text = format!("{}  Dock as Tab", icons::SQUARES_FOUR);
                    let hint = "Keep Assets as a tab in the layout";
                    if ui.button(text).on_hover_text(hint).clicked() {
                        dock = true;
                    }
                    ui.checkbox(&mut settings.auto_hide, "Auto-hide")
                        .on_hover_text("Put the tray away as soon as the mouse leaves it");
                });
            });
            inner.separator();
            run_panel!(world, &mut inner, crate::ui::ui_content_browser);
            crate::data_assets::lose_keys_to(&inner, &mut world.resource_mut::<EditorState>(), EditorTab::Assets);

            // Its top and right edges resize it.
            for (top, edge, cursor) in [
                (true, egui::Rect::from_x_y_ranges(rect.x_range(), rect.top()..=rect.top() + EDGE), egui::CursorIcon::ResizeVertical),
                (false, egui::Rect::from_x_y_ranges(rect.right() - EDGE..=rect.right(), rect.y_range()), egui::CursorIcon::ResizeHorizontal),
            ] {
                if !open {
                    break;
                }
                let response = ui.interact(edge, egui::Id::new(("content_drawer_edge", top)), egui::Sense::drag());
                if response.hovered() || response.dragged() {
                    ui.ctx().set_cursor_icon(cursor);
                }
                if response.dragged() {
                    resizing = true;
                    settings = resized(area, &settings, top, response.drag_delta());
                }
            }
        });
    if settings != layout.drawer_settings {
        layout.drawer_settings = settings;
    }
    if dock {
        layout.dock_drawer();
    }
    if !open {
        return true; // sliding down
    }
    let pointer = ctx.input(|i| i.pointer.interact_pos());
    let pressed = ctx.input(|i| i.pointer.any_pressed());
    if let Some(at) = pointer.filter(|_| pressed) {
        if press_closes_drawer(at, full, layout.drawer_button, ctx.layer_id_at(at)) {
            layout.close_drawer();
        }
    }
    // An asset dragged out of it: down, so it can be dropped in the viewport.
    let dragging = egui::DragAndDrop::has_payload_of_type::<crate::content::DraggedAsset>(ctx);
    let latest = ctx.pointer_latest_pos();
    if dragging && latest.is_some_and(|p| !full.contains(p)) {
        layout.close_drawer();
    }
    if layout.drawer_settings.auto_hide && layout.is_drawer_open() {
        let near = full.expand(AUTO_HIDE_MARGIN);
        let using = DrawerUse {
            // No mouse over the window (switched to another program): left as it is.
            mouse_near: latest.is_none_or(|p| near.contains(p)),
            over_menu: latest
                .and_then(|p| ctx.layer_id_at(p))
                .is_some_and(|l| matches!(l.order, egui::Order::Foreground | egui::Order::Tooltip)),
            typing: keys_on_layer(ctx, egui::LayerId::new(egui::Order::Middle, egui::Id::new("content_drawer"))),
            window_open: {
                let state = world.resource::<EditorState>();
                state.content.has_window() || state.importing.has_window()
            },
            resizing,
            dragging,
        };
        let now = ctx.input(|i| i.time);
        if auto_hide(&mut layout.away_since, now, using.in_use()) {
            layout.close_drawer();
        }
        ctx.request_repaint(); // to notice the time running out
    }
    true
}

/// The panels' look: rounded panels with dark gaps between them, the tab in
/// front the colour of its panel, the others darker; the panel being worked in
/// has its tab outlined in amber.
fn dock_style(egui_style: &egui::Style) -> egui_dock::Style {
    let mut style = egui_dock::Style::from_egui(egui_style);
    let panel = egui_style.visuals.panel_fill;
    let round = theme::PANEL_RADIUS;
    let gap = theme::PANEL_GAP as i8;
    style.dock_area_padding = Some(egui::Margin { left: gap, right: gap, top: 0, bottom: gap });
    style.main_surface_border_stroke = egui::Stroke::NONE;
    style.main_surface_border_rounding = egui::CornerRadius::ZERO;
    style.separator.width = theme::PANEL_GAP;
    style.separator.color_idle = theme::BG_DARKEST;
    style.separator.color_hovered = theme::BG_HOVER;
    style.separator.color_dragged = theme::ACCENT;
    style.tab_bar.bg_fill = theme::BG_DARKEST;
    style.tab_bar.height = 26.0;
    style.tab_bar.hline_color = egui::Color32::TRANSPARENT;
    style.tab_bar.corner_radius = egui::CornerRadius::ZERO;
    let tab = |bg: egui::Color32, text: egui::Color32, outline: egui::Color32| egui_dock::TabInteractionStyle {
        outline_color: outline,
        corner_radius: egui::CornerRadius { nw: round, ne: round, sw: 0, se: 0 },
        bg_fill: bg,
        text_color: text,
    };
    let none = egui::Color32::TRANSPARENT;
    style.tab.active = tab(panel, theme::TEXT, none);
    style.tab.focused = tab(panel, egui::Color32::WHITE, theme::ACCENT);
    style.tab.hovered = tab(theme::BG_BAR, egui::Color32::WHITE, none);
    style.tab.inactive = tab(theme::BG_BAR, theme::TEXT_DIM, none);
    style.tab.active_with_kb_focus = style.tab.active.clone();
    style.tab.focused_with_kb_focus = style.tab.focused.clone();
    style.tab.inactive_with_kb_focus = style.tab.inactive.clone();
    style.tab.hline_below_active_tab_name = false;
    style.tab.tab_body.bg_fill = panel;
    style.tab.tab_body.stroke = egui::Stroke::NONE;
    style.tab.tab_body.corner_radius = egui::CornerRadius { nw: 0, ne: round, sw: round, se: round };
    style.tab.tab_body.inner_margin = egui::Margin::symmetric(theme::PANEL_MARGIN, 6);
    style.buttons.close_tab_bg_fill = theme::BG_HOVER;
    style.buttons.close_tab_color = theme::TEXT_DIM;
    style.buttons.close_tab_active_color = egui::Color32::WHITE;
    style.overlay.selection_color = theme::ACCENT.gamma_multiply(0.35);
    style.overlay.button_color = theme::TEXT_DIM;
    style
}

// ---------------------------------------------------------------------------
// Keeping it between sessions
// ---------------------------------------------------------------------------

/// Screenshot runs (`--ui-screenshot`, `--screenshot`) start from the default
/// layout and keep nothing, so pictures don't depend on the user's layout or
/// change it.
pub(crate) fn is_screenshot_run() -> bool {
    std::env::args().any(|a| a == "--ui-screenshot" || a == "--screenshot")
}

/// The user's layout, or the default one.
pub fn startup_layout() -> EditorLayout {
    if is_screenshot_run() {
        return EditorLayout::default();
    }
    EditorLayout::load(&EditorLayout::file()).unwrap_or_default()
}

/// Writes the layout to the user's file when it has changed (looked at twice a second).
pub fn save_layout(layout: Res<EditorLayout>, mut frames: Local<u32>, mut written: Local<Option<String>>) {
    *frames += 1;
    if *frames % 30 != 0 || is_screenshot_run() {
        return;
    }
    let text = layout.to_ron();
    let file = EditorLayout::file();
    let last = written.get_or_insert_with(|| std::fs::read_to_string(&file).unwrap_or_default());
    if *last == text {
        return;
    }
    if let Some(dir) = file.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    match std::fs::write(&file, &text) {
        Ok(()) => *last = text,
        Err(e) => warn_once!("Can't save the editor layout to {}: {e}", file.display()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Draws tabs in a dock as the editor does, with the mouse at `pointer`
    /// (held down when `pressed`), and gives the cursor it shows. Each panel
    /// has a colour to drag, as Properties' colour pickers have.
    fn cursor_over_tabs(ctx: &egui::Context, pointer: egui::Pos2, pressed: bool, dock: &mut DockState<&'static str>) -> egui::CursorIcon {
        struct Names;
        impl TabViewer for Names {
            type Tab = &'static str;
            fn title(&mut self, tab: &mut &'static str) -> egui::WidgetText {
                (*tab).into()
            }
            fn ui(&mut self, ui: &mut egui::Ui, tab: &mut &'static str) {
                ui.dnd_drag_source(egui::Id::new(("colour", *tab)), *tab, |ui| {
                    ui.allocate_exact_size(egui::vec2(80.0, 30.0), egui::Sense::hover());
                });
            }
        }
        let mut events = vec![egui::Event::PointerMoved(pointer)];
        if pressed {
            let button = egui::PointerButton::Primary;
            events.push(egui::Event::PointerButton { pos: pointer, button, pressed, modifiers: Default::default() });
        }
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let input = egui::RawInput { events, screen_rect: Some(screen), ..Default::default() };
        let output = ctx.run(input, |ctx| {
            DockArea::new(dock).show(ctx, &mut Names);
            plain_pointer_over_tabs(ctx, dock);
        });
        output.platform_output.cursor_icon
    }

    #[test]
    fn a_tab_shows_the_plain_pointer_until_it_is_dragged() {
        let ctx = egui::Context::default();
        let mut dock = DockState::new(vec!["Properties", "Level Settings"]);
        let over_tab = egui::pos2(30.0, 10.0);
        let mut cursor = egui::CursorIcon::Default;
        for _ in 0..3 {
            cursor = cursor_over_tabs(&ctx, over_tab, false, &mut dock);
        }
        assert_eq!(cursor, egui::CursorIcon::Default, "hovered");
        cursor_over_tabs(&ctx, over_tab, true, &mut dock);
        for step in 1..=6 {
            cursor = cursor_over_tabs(&ctx, over_tab + egui::vec2(0.0, 20.0 * step as f32), false, &mut dock);
        }
        assert_eq!(cursor, egui::CursorIcon::Grabbing, "dragged");
    }

    /// Tabs whose titles don't fit their stack's width: those behind the one in front show
    /// their icon alone; where they fit, or in a stack of one, all their names.
    #[test]
    fn tabs_without_room_show_their_icon_alone() {
        let ctx = egui::Context::default();
        let mut dock = DockState::new(vec![EditorTab::Properties, EditorTab::LevelSettings, EditorTab::PhysicsMaterial]);
        let wide = |width: f32| egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 400.0));
        let leaf = |dock: &mut DockState<EditorTab>, width: f32| match &mut dock.main_surface_mut()[egui_dock::NodeIndex::root()] {
            Node::Leaf { rect, active, .. } => (*rect, *active) = (wide(width), egui_dock::TabIndex(2)),
            _ => unreachable!(),
        };
        let mut short = Vec::new();
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            leaf(&mut dock, 1200.0);
            assert!(short_titled(ctx, &dock).is_empty(), "room for all");
            leaf(&mut dock, 340.0);
            short = short_titled(ctx, &dock);
            let mut alone = DockState::new(vec![EditorTab::PhysicsMaterial]);
            if let Node::Leaf { rect, .. } = &mut alone.main_surface_mut()[egui_dock::NodeIndex::root()] {
                *rect = wide(20.0);
            }
            assert!(short_titled(ctx, &alone).is_empty(), "one alone keeps its name");
        });
        assert_eq!(short, [EditorTab::Properties, EditorTab::LevelSettings], "the one in front keeps its name");
    }

    #[test]
    fn what_is_dragged_inside_a_panel_keeps_its_hand() {
        let ctx = egui::Context::default();
        let mut dock = DockState::new(vec!["Properties", "Level Settings"]);
        let mut cursor = egui::CursorIcon::Default;
        for _ in 0..3 {
            cursor = cursor_over_tabs(&ctx, egui::pos2(20.0, 50.0), false, &mut dock);
        }
        assert_eq!(cursor, egui::CursorIcon::Grab);
    }

    #[test]
    fn panels_end_where_the_asset_tray_starts() {
        let area = egui::Rect::from_min_size(egui::pos2(0.0, 40.0), egui::vec2(1000.0, 600.0));
        let settings = DrawerSettings { height: Some(200.0), ..Default::default() };
        assert_eq!(tray_space(area, &settings, 1.0), 200.0, "up: its whole height");
        assert_eq!(tray_space(area, &settings, 0.5), 100.0, "sliding: what's up so far");
        assert_eq!(tray_space(area, &settings, 0.0), 0.0, "down: none");
    }

    /// The editor's panels drawn frame after frame (only Assets can be, in
    /// this world), 0.02 s apart; whether the Asset Tray was drawn.
    struct DockTest {
        ctx: egui::Context,
        world: World,
        time: f64,
    }

    impl DockTest {
        fn new() -> Self {
            let mut world = World::new();
            world.init_resource::<EditorState>();
            world.init_resource::<crate::thumbs::Thumbnails>();
            world.init_resource::<Assets<Image>>();
            world.init_resource::<nos_engine::prelude::ActiveSequence>();
            world.insert_resource(State::new(nos_engine::EngineMode::Editing));
            // Assets alone, as the other panels need more of the editor.
            world.insert_resource(EditorLayout { dock: DockState::new(vec![EditorTab::Viewport]), ..EditorLayout::default() });
            Self { ctx: egui::Context::default(), world, time: 0.0 }
        }

        fn frame(&mut self, change: impl FnOnce(&mut EditorLayout)) -> bool {
            self.time += 0.02;
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1200.0, 800.0))),
                time: Some(self.time),
                ..Default::default()
            };
            change(&mut self.world.resource_mut::<EditorLayout>());
            let world = &mut self.world;
            let output = self.ctx.run(input, |ctx| {
                world.resource_scope(|world, mut layout: Mut<EditorLayout>| draw_layout(ctx, world, &mut layout, None, false));
            });
            output.shapes.iter().any(|shape| matches!(&shape.shape, egui::Shape::Text(t) if t.galley.text().ends_with("Asset Tray")))
        }
    }

    #[test]
    fn docking_assets_while_the_tray_is_up_never_draws_both() {
        // Drawn twice in a frame, Assets' widgets have one id in two places,
        // which egui stops the program for in a build with debug checks.
        for dock in [EditorLayout::dock_drawer as fn(&mut EditorLayout), |layout| layout.open(EditorTab::Assets)] {
            let mut test = DockTest::new();
            assert!(!test.frame(|_| {}));
            test.frame(EditorLayout::content_drawer);
            assert!((0..10).map(|_| test.frame(|_| {})).last().unwrap(), "up");
            assert!(!test.frame(dock), "gone at once, not sliding down over its own tab");
            // Closed by its tab as soon as it's docked: the tray stays away.
            assert!(!test.frame(|layout| layout.close(EditorTab::Assets)));
            for _ in 0..10 {
                assert!(!test.frame(|_| {}));
            }
            // Up again with Ctrl+Space, and down, it slides as before.
            test.frame(EditorLayout::content_drawer);
            assert!((0..10).map(|_| test.frame(|_| {})).last().unwrap(), "up again");
            assert!(test.frame(EditorLayout::content_drawer), "sliding down");
            assert!(!(0..10).map(|_| test.frame(|_| {})).last().unwrap(), "down");
        }
    }

    fn where_is(layout: &EditorLayout, tab: EditorTab) -> Option<(SurfaceIndex, NodeIndex)> {
        layout.dock.find_tab(&tab).map(|(s, n, _)| (s, n))
    }

    /// The left-to-right columns of the main surface, each with its share of
    /// the window's width, when it is only columns side by side (no tab under
    /// another).
    fn columns(layout: &EditorLayout) -> Vec<(Vec<EditorTab>, f32)> {
        fn walk(tree: &Tree<EditorTab>, node: NodeIndex, width: f32, out: &mut Vec<(Vec<EditorTab>, f32)>) {
            match &tree[node] {
                Node::Leaf { tabs, .. } => out.push((tabs.clone(), width)),
                Node::Horizontal { fraction, .. } => {
                    walk(tree, node.left(), width * fraction, out);
                    walk(tree, node.right(), width * (1.0 - fraction), out);
                }
                other => panic!("only columns side by side, found {other:?}"),
            }
        }
        let mut out = Vec::new();
        walk(layout.dock.main_surface(), NodeIndex::root(), 1.0, &mut out);
        out
    }

    #[test]
    fn the_default_layout_is_our_own() {
        let layout = EditorLayout::default();
        let docked = [EditorTab::Viewport, EditorTab::Scene, EditorTab::Properties, EditorTab::LevelSettings];
        for tab in docked {
            assert!(layout.is_open(tab), "{tab:?} open");
            assert!(!layout.is_floating(tab), "{tab:?} docked");
        }
        assert_eq!(layout.open_tabs().len(), docked.len(), "each tab once");
        // Assets is the Asset Tray, down; the Timeline opens with a sequence.
        assert!(!layout.is_open(EditorTab::Assets) && !layout.is_drawer_open());
        assert!(!layout.is_open(EditorTab::Timeline));
        // Level Settings is a tab beside Properties, Properties in front.
        assert_eq!(layout.stack_of(EditorTab::Properties), vec![EditorTab::Properties, EditorTab::LevelSettings]);
        assert!(layout.is_in_front(EditorTab::Properties));
        assert!(!layout.is_in_front(EditorTab::LevelSettings));
        // Three columns, each full height: Scene, the viewport, Properties.
        let columns = columns(&layout);
        let tabs: Vec<_> = columns.iter().map(|(tabs, _)| tabs.clone()).collect();
        assert_eq!(
            tabs,
            [vec![EditorTab::Scene], vec![EditorTab::Viewport], vec![EditorTab::Properties, EditorTab::LevelSettings]]
        );
        // The viewport the widest; Scene and Properties narrower side columns.
        let widths: Vec<f32> = columns.iter().map(|(_, w)| *w).collect();
        assert!(widths[1] > 0.5, "{widths:?}");
        assert!(widths[0] > 0.1 && widths[0] < 0.25 && widths[2] > 0.15 && widths[2] < 0.25, "{widths:?}");
        assert_eq!(layout.version, LAYOUT_VERSION);
    }

    #[test]
    fn the_default_properties_column_fits_three_full_vector_boxes_at_1600_px() {
        let columns = columns(&EditorLayout::default());
        // The dock is the window less a gap at each side; half a gap between columns.
        let dock = 1600.0 - 2.0 * theme::PANEL_GAP;
        let panel = columns[2].1 * dock - theme::PANEL_GAP / 2.0;
        let inside = panel - 2.0 * f32::from(theme::PANEL_MARGIN) - theme::INDENT;
        assert!(inside >= crate::details::VECTOR_ROW, "{inside} < {}", crate::details::VECTOR_ROW);
    }

    #[test]
    fn closing_and_opening_a_tab_puts_it_back_in_its_stack() {
        let mut layout = EditorLayout::default();
        layout.close(EditorTab::LevelSettings);
        assert!(!layout.is_open(EditorTab::LevelSettings));
        assert_eq!(layout.stack_of(EditorTab::Properties), vec![EditorTab::Properties]);
        layout.open(EditorTab::LevelSettings);
        assert_eq!(layout.stack_of(EditorTab::Properties), vec![EditorTab::Properties, EditorTab::LevelSettings]);
        assert!(layout.is_in_front(EditorTab::LevelSettings), "opened in front");
        assert!(!layout.is_floating(EditorTab::LevelSettings));
    }

    #[test]
    fn a_tab_alone_in_its_stack_goes_back_beside_its_neighbours() {
        let mut layout = EditorLayout::default();
        let before = columns(&layout);
        layout.close(EditorTab::Scene);
        assert!(!layout.is_open(EditorTab::Scene));
        // The viewport and Properties take the whole width meanwhile.
        assert_eq!(columns(&layout).len(), 2);
        layout.open(EditorTab::Scene);
        let after = columns(&layout);
        assert_eq!(after.len(), 3, "the left column again");
        for ((tabs, width), (tabs_before, width_before)) in after.iter().zip(&before) {
            assert_eq!(tabs, tabs_before);
            assert!((width - width_before).abs() < 1e-4, "same size: {width} {width_before}");
        }
        // Properties too: back on the right, Level Settings with it.
        layout.close(EditorTab::LevelSettings);
        layout.close(EditorTab::Properties);
        layout.open(EditorTab::Properties);
        layout.open(EditorTab::LevelSettings);
        let tabs: Vec<_> = columns(&layout).into_iter().map(|(tabs, _)| tabs).collect();
        assert_eq!(tabs[2], [EditorTab::Properties, EditorTab::LevelSettings], "{tabs:?}");
    }

    #[test]
    fn a_tab_with_nowhere_to_go_floats() {
        let mut layout = EditorLayout::default();
        // Never open before: under the viewport, as Unreal docks it.
        layout.open(EditorTab::Timeline);
        assert!(layout.is_open(EditorTab::Timeline));
        assert!(!layout.is_floating(EditorTab::Timeline), "under the viewport again");
        let (_, sequencer) = where_is(&layout, EditorTab::Timeline).unwrap();
        let (_, viewport) = where_is(&layout, EditorTab::Viewport).unwrap();
        assert_eq!(sequencer.parent(), viewport.parent());
        // Closed and opened again: back there too.
        layout.close(EditorTab::Timeline);
        layout.open(EditorTab::Timeline);
        let (_, sequencer) = where_is(&layout, EditorTab::Timeline).unwrap();
        assert_eq!(sequencer.parent(), where_is(&layout, EditorTab::Viewport).unwrap().1.parent());
        // With only a closed tab to go back to: a window of its own, as Unreal's.
        layout.close(EditorTab::Timeline);
        layout.homes.insert(EditorTab::Timeline, Home::With(vec![EditorTab::Scene]));
        layout.close(EditorTab::Scene);
        layout.dock.remove_tab(layout.dock.find_tab(&EditorTab::Viewport).unwrap());
        layout.open(EditorTab::Timeline);
        assert!(layout.is_floating(EditorTab::Timeline), "a window of its own");
    }

    #[test]
    fn opening_an_open_tab_brings_it_to_the_front() {
        let mut layout = EditorLayout::default();
        layout.open(EditorTab::LevelSettings);
        assert!(layout.is_in_front(EditorTab::LevelSettings));
        assert!(!layout.is_in_front(EditorTab::Properties));
        assert_eq!(layout.open_tabs().len(), 4, "not opened twice");
    }

    #[test]
    fn floating_a_tab_and_loading_the_default_layout() {
        let mut layout = EditorLayout::default();
        layout.float(EditorTab::Properties);
        assert!(layout.is_floating(EditorTab::Properties));
        assert_eq!(layout.stack_of(EditorTab::Properties), vec![EditorTab::Properties]);
        assert_eq!(layout.stack_of(EditorTab::LevelSettings), vec![EditorTab::LevelSettings]);
        // Closed from its window and opened again: back with World Settings.
        layout.close(EditorTab::Properties);
        layout.homes.remove(&EditorTab::Properties);
        layout.open(EditorTab::Properties);
        assert!(!layout.is_floating(EditorTab::Properties));
        assert_eq!(layout.stack_of(EditorTab::Properties), vec![EditorTab::LevelSettings, EditorTab::Properties]);
        let layout = EditorLayout::default();
        assert!(!layout.is_floating(EditorTab::Properties));
    }

    #[test]
    fn ctrl_space_opens_and_closes_the_content_drawer() {
        let mut layout = EditorLayout::default();
        layout.content_drawer();
        assert!(layout.is_drawer_open());
        assert!(!layout.is_open(EditorTab::Assets), "a drawer, not a tab");
        layout.content_drawer();
        assert!(!layout.is_drawer_open());
        // Losing focus closes it; it's never saved open.
        layout.content_drawer();
        layout.close_drawer();
        assert!(!layout.is_drawer_open());
        layout.content_drawer();
        let back = EditorLayout::from_ron(&layout.to_ron()).unwrap();
        assert!(!back.is_drawer_open());
    }

    #[test]
    fn dock_in_layout_makes_the_drawer_a_tab() {
        let mut layout = EditorLayout::default();
        layout.content_drawer();
        layout.dock_drawer();
        assert!(!layout.is_drawer_open());
        assert!(layout.is_in_front(EditorTab::Assets));
        assert!(!layout.is_floating(EditorTab::Assets));
        // Under the viewport, as Unreal docks it: Scene and Properties stay full height.
        let (_, browser) = where_is(&layout, EditorTab::Assets).unwrap();
        let (_, viewport) = where_is(&layout, EditorTab::Viewport).unwrap();
        assert_eq!(browser.parent(), viewport.parent());
        assert!(browser.is_right() && viewport.is_left());
        assert!(matches!(layout.dock.main_surface()[viewport.parent().unwrap()], Node::Vertical { .. }));
        let (_, scene) = where_is(&layout, EditorTab::Scene).unwrap();
        assert_eq!(scene.parent(), Some(NodeIndex::root()), "Scene still the whole left");
        // Docked, Ctrl+Space hides the tab and shows it again in its place
        // (the user's choice), with no drawer.
        layout.open(EditorTab::Timeline);
        assert_eq!(layout.stack_of(EditorTab::Timeline), vec![EditorTab::Assets, EditorTab::Timeline]);
        layout.content_drawer();
        assert!(!layout.is_open(EditorTab::Assets), "hidden");
        assert!(!layout.is_drawer_open());
        layout.content_drawer();
        assert!(layout.is_in_front(EditorTab::Assets), "back");
        assert_eq!(layout.stack_of(EditorTab::Assets), vec![EditorTab::Timeline, EditorTab::Assets]);
        assert!(!layout.is_drawer_open());
        // Hidden with Ctrl+Space is kept between sessions.
        layout.content_drawer();
        let mut back = EditorLayout::from_ron(&layout.to_ron()).unwrap();
        back.content_drawer();
        assert!(back.is_open(EditorTab::Assets) && !back.is_drawer_open());
        // Its tab closed with its X, Ctrl+Space is the drawer again.
        layout.content_drawer();
        assert!(layout.is_open(EditorTab::Assets));
        layout.close(EditorTab::Assets);
        layout.content_drawer();
        assert!(layout.is_drawer_open());
        // Window > Content Browser 1 docks it where it was, and the drawer goes.
        layout.open(EditorTab::Assets);
        assert!(!layout.is_drawer_open());
        assert_eq!(layout.stack_of(EditorTab::Assets), vec![EditorTab::Timeline, EditorTab::Assets]);
    }

    #[test]
    fn a_floating_content_browser_hidden_with_ctrl_space_comes_back_floating() {
        let mut layout = EditorLayout::default();
        layout.dock_drawer();
        layout.float(EditorTab::Assets);
        assert!(layout.is_floating(EditorTab::Assets));
        layout.content_drawer();
        assert!(!layout.is_open(EditorTab::Assets), "hidden");
        layout.content_drawer();
        assert!(layout.is_floating(EditorTab::Assets), "floating again, not docked");
        assert!(!layout.is_drawer_open());
        // Where its window was, once drawn: the same place and size.
        layout.homes.insert(
            EditorTab::Scene,
            Home::Floating { rect: Some(egui::Rect::from_min_size(egui::pos2(300.0, 200.0), egui::vec2(350.0, 400.0))) },
        );
        layout.dock.remove_tab(layout.dock.find_tab(&EditorTab::Scene).unwrap());
        layout.open(EditorTab::Scene);
        assert!(layout.is_floating(EditorTab::Scene));
    }

    #[test]
    fn a_new_asset_shows_the_content_browser() {
        let mut state = EditorState::default();
        state.content.reveal("Prefabs/Lamp.prefab.ron");
        assert!(state.content.take_show_request());
        assert!(!state.content.take_show_request(), "once");
    }

    #[test]
    fn showing_an_asset_opens_the_drawer_or_the_tab() {
        let mut layout = EditorLayout::default();
        layout.show_content_browser();
        layout.show_content_browser();
        assert!(layout.is_drawer_open(), "stays up");
        layout.dock_drawer();
        layout.open(EditorTab::Timeline);
        layout.show_content_browser();
        assert!(layout.is_in_front(EditorTab::Assets));
        assert!(!layout.is_drawer_open());
    }

    #[test]
    fn the_drawer_slides_up_from_the_status_bar_and_closes_on_a_click_elsewhere() {
        let area = egui::Rect::from_min_max(egui::pos2(0.0, 70.0), egui::pos2(1600.0, 874.0));
        let settings = DrawerSettings::default();
        let up = drawer_rect(area, &settings, 1.0);
        assert_eq!(up.bottom(), area.bottom(), "its bottom on the status bar");
        assert_eq!(up.width(), area.width());
        assert!(up.height() > area.height() * 0.3 && up.height() < area.height() * 0.5);
        assert_eq!(drawer_rect(area, &settings, 0.0).top(), area.bottom(), "down: hidden under the status bar");
        let half = drawer_rect(area, &settings, 0.5);
        assert!(half.top() > up.top());
        // While sliding, it takes clicks only where it's drawn, never on the status bar.
        let shown = drawer_shown_rect(area, &settings, 0.5);
        assert_eq!(shown.top(), half.top());
        assert_eq!(shown.bottom(), area.bottom());
        assert!(half.bottom() > area.bottom());
        assert!(drawer_shown_rect(area, &settings, 0.0).height() <= 0.0);

        let panels = Some(egui::LayerId::background());
        let menu = Some(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("menu")));
        let button = Some(egui::Rect::from_min_size(egui::pos2(8.0, 878.0), egui::vec2(140.0, 20.0)));
        let viewport = egui::pos2(600.0, 200.0);
        assert!(press_closes_drawer(viewport, up, button, panels), "a click in the viewport");
        assert!(!press_closes_drawer(up.center(), up, button, panels), "a click in it");
        assert!(!press_closes_drawer(viewport, up, button, menu), "its own menu or window");
        let floating_tab = Some(egui::LayerId::new(egui::Order::Middle, egui::Id::new("window")));
        assert!(press_closes_drawer(viewport, up, button, floating_tab), "a floating tab's window");
        assert!(!press_closes_drawer(egui::pos2(20.0, 886.0), up, button, panels), "its button closes it itself");
        assert!(press_closes_drawer(egui::pos2(400.0, 886.0), up, button, panels), "the rest of the status bar");
    }

    #[test]
    fn the_drawer_is_resized_by_its_edges_and_stays_on_screen() {
        let area = egui::Rect::from_min_max(egui::pos2(0.0, 70.0), egui::pos2(1600.0, 874.0));
        let settings = DrawerSettings::default();
        // Its top edge dragged up 100: 100 taller; its right edge left 600: narrower.
        let taller = resized(area, &settings, true, egui::vec2(0.0, -100.0));
        let before = drawer_size(area, &settings);
        assert!((drawer_size(area, &taller).y - (before.y + 100.0)).abs() < 1e-3);
        assert_eq!(taller.width, None, "width untouched");
        let narrower = resized(area, &taller, false, egui::vec2(-600.0, 0.0));
        assert_eq!(narrower.width, Some(1000.0));
        let rect = drawer_rect(area, &narrower, 1.0);
        assert_eq!((rect.left(), rect.width()), (0.0, 1000.0), "from the left, by the Asset Tray button");
        // Never smaller than its minimum, never bigger than the space.
        let tiny = resized(area, &narrower, false, egui::vec2(-5000.0, 0.0));
        assert_eq!(drawer_size(area, &tiny).x, DRAWER_MIN.x);
        let tiny = resized(area, &tiny, true, egui::vec2(0.0, 5000.0));
        assert_eq!(drawer_size(area, &tiny).y, DRAWER_MIN.y);
        let huge = DrawerSettings { height: Some(5000.0), width: Some(5000.0), ..settings };
        assert_eq!(drawer_size(area, &huge), area.size());
        // The window made smaller: still all on screen.
        let small = egui::Rect::from_min_max(egui::pos2(0.0, 70.0), egui::pos2(900.0, 500.0));
        let rect = drawer_rect(small, &narrower, 1.0);
        assert!(small.contains_rect(rect), "{rect:?} inside {small:?}");
    }

    #[test]
    fn auto_hide_waits_a_moment_after_the_mouse_leaves() {
        let mut away = None;
        assert!(!auto_hide(&mut away, 1.0, true));
        assert!(!auto_hide(&mut away, 1.1, false), "just left");
        assert!(!auto_hide(&mut away, 1.1 + AUTO_HIDE_GRACE / 2.0, false));
        // Back before the time's up: it starts again.
        assert!(!auto_hide(&mut away, 1.3, true));
        assert_eq!(away, None);
        assert!(!auto_hide(&mut away, 2.0, false));
        assert!(auto_hide(&mut away, 2.0 + AUTO_HIDE_GRACE, false), "gone");

        // The mouse gone but the drawer still in use: it stays up, however long.
        let away_mouse = DrawerUse::default();
        assert!(!away_mouse.in_use());
        for (what, using) in [
            ("typing in its search box", DrawerUse { typing: true, ..away_mouse }),
            ("Rename / New folder / Delete Assets open", DrawerUse { window_open: true, ..away_mouse }),
            ("on its right-click menu", DrawerUse { over_menu: true, ..away_mouse }),
            ("resizing it", DrawerUse { resizing: true, ..away_mouse }),
            ("dragging an asset out", DrawerUse { dragging: true, ..away_mouse }),
        ] {
            let mut away = None;
            for t in 0..20 {
                assert!(!auto_hide(&mut away, 5.0 + t as f64 * 0.1, using.in_use()), "{what}");
            }
            // Done with it, the mouse still away: down after the grace.
            assert!(!auto_hide(&mut away, 7.0, away_mouse.in_use()));
            assert!(auto_hide(&mut away, 7.0 + AUTO_HIDE_GRACE, away_mouse.in_use()), "{what}, then done");
        }
    }

    /// The search box in the drawer with the keys counts as typing in it; one
    /// in a panel doesn't.
    #[test]
    fn typing_in_the_drawer_is_found() {
        let ctx = egui::Context::default();
        let drawer = egui::LayerId::new(egui::Order::Middle, egui::Id::new("content_drawer"));
        let mut time = 0.0;
        let mut frame = |focus_in_drawer: bool| {
            time += 0.02;
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0))),
                time: Some(time),
                ..Default::default()
            };
            let mut text = String::new();
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let edit = ui.text_edit_singleline(&mut text);
                    if !focus_in_drawer {
                        edit.request_focus();
                    }
                });
                egui::Area::new(egui::Id::new("content_drawer"))
                    .order(egui::Order::Middle)
                    .fixed_pos(egui::pos2(0.0, 300.0))
                    .show(ctx, |ui| {
                        let edit = ui.text_edit_singleline(&mut text.clone());
                        if focus_in_drawer {
                            edit.request_focus();
                        }
                    });
            });
            keys_on_layer(&ctx, drawer)
        };
        frame(true);
        assert!(frame(true), "its search box has the keys");
        frame(false);
        assert!(!frame(false), "a text box in a panel has them");
    }

    #[test]
    fn the_drawer_settings_are_the_users_and_survive_the_default_layout() {
        let mut layout = EditorLayout::default();
        assert!(!layout.drawer_settings.auto_hide, "off until chosen");
        layout.drawer_settings = DrawerSettings { auto_hide: true, height: Some(300.0), width: Some(900.0) };
        let back = EditorLayout::from_ron(&layout.to_ron()).unwrap();
        assert_eq!(back.drawer_settings, layout.drawer_settings);
        // A file from before has none: the defaults.
        let old = layout.to_ron().replace(",drawer_settings:(auto_hide:true,height:Some(300.0),width:Some(900.0))", "");
        assert_ne!(old, layout.to_ron());
        assert_eq!(EditorLayout::from_ron(&old).unwrap().drawer_settings, DrawerSettings::default());
        // Window > Load Layout > Default Editor Layout keeps them.
        layout.float(EditorTab::Properties);
        layout.reset();
        assert!(!layout.is_floating(EditorTab::Properties));
        assert!(layout.drawer_settings.auto_hide);
    }

    #[test]
    fn the_layout_is_saved_and_restored() {
        let mut layout = EditorLayout::default();
        layout.dock_drawer();
        layout.open(EditorTab::Timeline);
        layout.close(EditorTab::Timeline);
        layout.float(EditorTab::LevelSettings);
        layout.remember_homes(); // as every frame
        let text = layout.to_ron();
        let back = EditorLayout::from_ron(&text).expect("reads back");
        assert!(!back.is_open(EditorTab::Timeline));
        assert!(back.is_floating(EditorTab::LevelSettings));
        assert_eq!(back.to_ron(), text);
        // Where a closed tab goes is kept too.
        let mut back = back;
        back.open(EditorTab::Timeline);
        assert_eq!(back.stack_of(EditorTab::Timeline), vec![EditorTab::Assets, EditorTab::Timeline]);
        // A broken file, or one with a tab twice, isn't used.
        assert!(EditorLayout::from_ron("not a layout").is_none());
        let doubled = EditorLayout {
            dock: DockState::new(vec![EditorTab::Viewport, EditorTab::Viewport]),
            ..EditorLayout::default()
        };
        assert!(EditorLayout::from_ron(&doubled.to_ron()).is_none());
    }

    #[test]
    fn a_hidden_viewport_lets_go_of_the_mouse() {
        use nos_engine::widget::PictureCursor;
        let mut world = World::new();
        world.init_resource::<EditorState>();
        world.insert_resource(PictureCursor::At(Some(Vec2::new(100.0, 80.0))));
        after_tabs(&mut world, &[EditorTab::Viewport, EditorTab::Scene]);
        assert_eq!(*world.resource::<PictureCursor>(), PictureCursor::At(Some(Vec2::new(100.0, 80.0))));
        after_tabs(&mut world, &[EditorTab::Scene, EditorTab::Properties]);
        assert_eq!(*world.resource::<PictureCursor>(), PictureCursor::At(None), "closed or behind another tab");
    }

    #[test]
    fn the_tab_menu_says_close_tab_and_undock_even_from_an_old_file() {
        let mut layout = EditorLayout::from_ron(&EditorLayout::default().to_ron()).unwrap();
        assert_eq!(layout.dock.translations.tab_context_menu.eject_button, "Eject", "egui_dock's, saved");
        set_tab_menu_words(&mut layout.dock);
        assert_eq!(layout.dock.translations.tab_context_menu.close_button, "Close Tab");
        assert_eq!(layout.dock.translations.tab_context_menu.eject_button, "Undock");
    }

    #[test]
    fn tabs_are_found_by_name() {
        assert_eq!(EditorTab::from_name("Level Settings"), Some(EditorTab::LevelSettings));
        assert_eq!(EditorTab::from_name("viewport"), Some(EditorTab::Viewport));
        assert_eq!(EditorTab::from_name("assets"), Some(EditorTab::Assets));
        assert_eq!(EditorTab::from_name("scene"), Some(EditorTab::Scene));
        assert_eq!(EditorTab::from_name("project-settings"), Some(EditorTab::ProjectSettings));
        assert_eq!(EditorTab::from_name("preferences"), Some(EditorTab::Preferences));
        assert_eq!(EditorTab::from_name("Nothing"), None);
    }

    #[test]
    fn the_tabs_have_our_own_names() {
        let titles = EditorTab::ALL.map(EditorTab::title);
        assert_eq!(titles, ["Viewport", "Assets", "Properties", "Scene", "Level Settings", "Data File", "Data Table", "Curve", "Physics Material", "Import Settings", "Model", "Texture", "Sound", "Animation States", "Material", "Particle System", "Timeline", "Messages", "Console", "Profiler"]);
        assert_eq!(EditorTab::EVERY[..20], EditorTab::ALL, "every tab: the panels, then the windows");
        assert_eq!(EditorTab::EVERY[20].title(), "Project Settings");
        assert_eq!(EditorTab::EVERY[21].title(), "Preferences");
    }

    /// The Model tab opens beside the Viewport, which Play brings to the front again.
    #[test]
    fn play_shows_the_viewport_a_model_hid() {
        let mut world = World::new();
        world.init_resource::<EditorState>();
        world.insert_resource(EditorLayout::default());
        let play = |world: &mut World| {
            world.run_system_cached(viewport_to_front).unwrap();
            world.resource_mut::<EditorState>().open_tab.take()
        };
        assert_eq!(play(&mut world), None, "it's seen already");
        world.resource_mut::<EditorLayout>().open(EditorTab::Model);
        assert!(world.resource::<EditorLayout>().is_hidden(EditorTab::Viewport));
        assert_eq!(play(&mut world), Some(EditorTab::Viewport));
        world.resource_mut::<EditorLayout>().open(EditorTab::Viewport);
        assert!(world.resource::<EditorLayout>().is_hidden(EditorTab::Model));
        world.resource_mut::<EditorLayout>().close(EditorTab::Viewport);
        assert_eq!(play(&mut world), None, "closed by the person");
    }

    #[test]
    fn messages_open_under_the_viewport_beside_assets_and_the_timeline() {
        let mut layout = EditorLayout::default();
        assert!(!layout.is_open(EditorTab::Messages), "not in the default layout: opened by a failed build or Window");
        layout.open(EditorTab::Messages);
        assert!(layout.is_in_front(EditorTab::Messages) && !layout.is_floating(EditorTab::Messages));
        layout.open(EditorTab::Assets);
        assert!(layout.stack_of(EditorTab::Assets).contains(&EditorTab::Messages), "in one stack");
    }

    #[test]
    fn the_console_opens_under_the_viewport_beside_messages() {
        let mut layout = EditorLayout::default();
        assert!(!layout.is_open(EditorTab::Console), "not in the default layout: opened from Window");
        layout.open(EditorTab::Console);
        assert!(layout.is_in_front(EditorTab::Console) && !layout.is_floating(EditorTab::Console));
        assert!(!layout.stack_of(EditorTab::Console).contains(&EditorTab::Viewport), "under it, not over it");
        layout.open(EditorTab::Messages);
        assert!(layout.stack_of(EditorTab::Messages).contains(&EditorTab::Console), "in one stack");
        assert_eq!(EditorTab::from_name("console"), Some(EditorTab::Console));
    }

    #[test]
    fn the_profiler_opens_under_the_viewport_beside_the_console() {
        let mut layout = EditorLayout::default();
        assert!(!layout.is_open(EditorTab::Profiler), "not in the default layout: opened from Window");
        layout.open(EditorTab::Console);
        layout.open(EditorTab::Profiler);
        assert!(layout.is_in_front(EditorTab::Profiler) && !layout.is_floating(EditorTab::Profiler));
        assert!(layout.stack_of(EditorTab::Profiler).contains(&EditorTab::Console), "in one stack");
        assert_eq!(EditorTab::from_name("profiler"), Some(EditorTab::Profiler));
    }

    #[test]
    fn preferences_open_in_a_window_of_their_own() {
        let mut layout = EditorLayout::default();
        layout.open(EditorTab::Preferences);
        assert!(layout.is_floating(EditorTab::Preferences), "not docked into a panel");
        assert!(EditorTab::Preferences.float_size().x >= 700.0, "room for its sections and rows");
        layout.open(EditorTab::Preferences);
        assert_eq!(layout.open_tabs().iter().filter(|t| **t == EditorTab::Preferences).count(), 1, "once");
    }

    #[test]
    fn project_settings_opens_in_a_wide_window_of_its_own() {
        let mut layout = EditorLayout::default();
        layout.open(EditorTab::ProjectSettings);
        assert!(layout.is_floating(EditorTab::ProjectSettings), "not docked into a panel");
        let size = EditorTab::ProjectSettings.float_size();
        assert!(size.x > FLOAT_SIZE.x && size.x >= 700.0, "room for its sections and settings: {size:?}");
        layout.open(EditorTab::ProjectSettings);
        assert_eq!(layout.open_tabs().iter().filter(|t| **t == EditorTab::ProjectSettings).count(), 1, "once");
        // Saved with the layout, and read back.
        let read = EditorLayout::from_ron(&layout.to_ron()).unwrap();
        assert!(read.is_floating(EditorTab::ProjectSettings));
    }

    /// A layout written by the editor before rule 15 (tabs named Outliner,
    /// Details, WorldSettings), as it was in `.editor/EditorLayout.ron`.
    const UNREAL_NAMES_LAYOUT: &str = include_str!("../testdata/EditorLayout-unreal-names.ron");

    #[test]
    fn an_old_layout_file_opens_in_the_new_default_once() {
        // Saved before the layout had a version: Unreal's places and names.
        assert!(UNREAL_NAMES_LAYOUT.contains("tabs:[Outliner]") && UNREAL_NAMES_LAYOUT.contains("tabs:[Details,WorldSettings]"));
        assert!(!UNREAL_NAMES_LAYOUT.contains("version"));
        // With the user's Asset Tray settings (auto-hide, its height).
        let old = format!("{},drawer_settings:(auto_hide:true,height:Some(300.0),width:None))", UNREAL_NAMES_LAYOUT.trim_end().strip_suffix(')').unwrap());
        let layout = EditorLayout::from_ron(&old).expect("opens");
        let mut fresh = EditorLayout::default();
        fresh.drawer_settings = DrawerSettings { auto_hide: true, height: Some(300.0), width: None };
        assert_eq!(layout.to_ron(), fresh.to_ron(), "the new default, the tray settings kept");
        let saved = layout.to_ron();
        assert!(saved.starts_with(&format!("(version:{LAYOUT_VERSION},")), "{saved}");
        for old_name in ["Outliner", "Details", "WorldSettings"] {
            assert!(!saved.contains(old_name), "{old_name} in {saved}");
        }
        // From then on it's the user's: their changes are kept.
        let mut layout = layout;
        layout.float(EditorTab::Properties);
        layout.close(EditorTab::Scene);
        let back = EditorLayout::from_ron(&layout.to_ron()).expect("opens");
        assert!(back.is_floating(EditorTab::Properties));
        assert!(!back.is_open(EditorTab::Scene));
        // A version from the future is read as it is.
        let newer = layout.to_ron().replacen(&format!("(version:{LAYOUT_VERSION},"), &format!("(version:{},", LAYOUT_VERSION + 1), 1);
        assert!(EditorLayout::from_ron(&newer).unwrap().is_floating(EditorTab::Properties));
        // On disk, as at start: the same.
        let file = std::env::temp_dir().join(format!("nos-old-layout-{}.ron", std::process::id()));
        std::fs::write(&file, UNREAL_NAMES_LAYOUT).unwrap();
        let loaded = EditorLayout::load(&file).unwrap_or_default();
        let _ = std::fs::remove_file(&file);
        assert_eq!(loaded.to_ron(), EditorLayout::default().to_ron());
    }

    #[test]
    fn a_layout_with_a_tab_it_doesnt_know_falls_back_to_the_default() {
        let unknown = UNREAL_NAMES_LAYOUT.replace("tabs:[Outliner]", "tabs:[PlaceActors]");
        assert!(EditorLayout::from_ron(&unknown).is_none());
        let file = std::env::temp_dir().join(format!("nos-unknown-layout-{}.ron", std::process::id()));
        std::fs::write(&file, unknown).unwrap();
        let layout = EditorLayout::load(&file).unwrap_or_default();
        let _ = std::fs::remove_file(&file);
        assert_eq!(layout.to_ron(), EditorLayout::default().to_ron(), "the default layout");
    }

    /// What the Window menu shows, and what clicking a line does.
    struct MenuTest {
        ctx: egui::Context,
        time: f64,
    }

    impl MenuTest {
        fn frame(&mut self, layout: &mut EditorLayout, events: Vec<egui::Event>) -> Vec<(String, egui::Pos2)> {
            self.time += 0.01;
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(400.0, 600.0))),
                time: Some(self.time),
                events,
                ..Default::default()
            };
            let output = self.ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| window_menu(ui, layout));
            });
            let texts = output.shapes.iter().filter_map(|shape| match &shape.shape {
                egui::Shape::Text(t) => Some((t.galley.text().to_owned(), t.pos + t.galley.size() / 2.0)),
                _ => None,
            });
            texts.collect()
        }

        fn click(&mut self, layout: &mut EditorLayout, at: egui::Pos2) {
            let button = |pressed| egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            self.frame(layout, vec![egui::Event::PointerMoved(at)]);
            self.frame(layout, vec![button(true)]);
            self.frame(layout, vec![button(false)]);
        }
    }

    #[test]
    fn the_window_menu_lists_every_tab_and_opens_it() {
        let mut layout = EditorLayout::default();
        let mut test = MenuTest { ctx: egui::Context::default(), time: 0.0 };
        let texts = test.frame(&mut layout, vec![]);
        let texts = test.frame(&mut layout, vec![]).into_iter().chain(texts).collect::<Vec<_>>();
        for tab in EditorTab::ALL {
            assert!(texts.iter().any(|(t, _)| t == tab.title()), "{} in the Window menu", tab.title());
        }
        assert!(texts.iter().any(|(t, _)| t.contains("Load Layout")));

        // A closed tab is still listed, and clicking it opens it.
        layout.close(EditorTab::Scene);
        let texts = test.frame(&mut layout, vec![]);
        let (_, at) = texts.iter().find(|(t, _)| t == "Scene").expect("listed while closed").clone();
        test.click(&mut layout, at);
        assert!(layout.is_open(EditorTab::Scene));
    }
}
