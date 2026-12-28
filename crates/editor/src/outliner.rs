//! Outliner: everything in the level, in folders.

use std::collections::{BTreeSet, HashSet};

use bevy::{ecs::system::InMut, pbr::LightProbe, prelude::*};
use bevy_egui::egui;
use nos_engine::{
    actor::place_kept_attached,
    level::{apply_object, despawn_object, object_data, object_data_named, LevelAttach},
    prelude::*,
};

use crate::{
    content::{after_move, file_name, join, parent},
    object_picker::ObjectPick,
    selection::{set_hidden, set_locked, show_all, Selection},
    theme::{self, icons, Row},
    ui::{assets_root, EditorHidden, EditorState},
};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Node {
    Folder(String),
    Object(Entity),
}

#[derive(Default)]
pub struct Outliner {
    search: String,
    open: HashSet<Node>,
    /// What's being renamed, and the text so far.
    renaming: Option<(Node, String)>,
    /// The folder that's selected, where new things go.
    pub folder: Option<String>,
    /// The selection this last scrolled to.
    shown: Option<Entity>,
    reveal: bool,
}

impl Outliner {
    /// Opens a folder, e.g. "Living Room".
    pub fn open_folder(&mut self, folder: &str) {
        self.open.insert(Node::Folder(folder.to_owned()));
    }

    #[cfg(test)]
    pub fn is_renaming(&self) -> bool {
        self.renaming.is_some()
    }

    /// Turns an object's row into a text field with its name (Rename, F2).
    pub fn start_renaming(&mut self, entity: Entity, name: String) {
        self.renaming = Some((Node::Object(entity), name));
    }

    /// The object being renamed, and its text so far.
    #[cfg(test)]
    pub fn renaming_object(&self) -> Option<(Entity, &str)> {
        match &self.renaming {
            Some((Node::Object(entity), text)) => Some((*entity, text.as_str())),
            _ => None,
        }
    }
}

#[derive(Clone)]
struct Item {
    entity: Entity,
    name: String,
    folder: String,
    icon: &'static str,
    color: egui::Color32,
    has_parts: bool,
    /// Parts of a model and things that only exist while playing aren't.
    in_level: bool,
    hidden: bool,
    locked: bool,
    /// The object it's attached to, under whose row it's listed (as Unreal's attached
    /// actors); its folder is that one's.
    under: Option<Entity>,
}

#[derive(Debug, PartialEq)]
enum Action {
    Rename(Entity, String),
    Duplicate(Vec<Entity>),
    Delete(Vec<Entity>),
    /// Also lets go of those attached, where they are, as Unreal's.
    MoveObjects(Vec<Entity>, String),
    /// Attaches them to the object, where they are (dropped on its row).
    Attach(Vec<Entity>, Entity),
    Hide(Vec<Entity>, bool),
    Lock(Vec<Entity>, bool),
    ShowAll,
    /// Also how folders are renamed.
    MoveFolder { from: String, to: String },
    NewFolder(String),
    /// Its contents move up.
    RemoveFolder(String),
    SortLoose,
    SaveAsset(Vec<Entity>, String),
    /// Keep Changes of what's selected, while playing.
    Keep,
}

/// Icon and colour of an object.
pub fn look_of(kind: &ObjectKind, has_actor: bool) -> (&'static str, egui::Color32) {
    use theme::kind;
    match kind {
        ObjectKind::PointLight { .. } => (icons::LIGHTBULB, kind::LIGHT),
        ObjectKind::SpotLight { .. } => (icons::FLASHLIGHT, kind::LIGHT),
        ObjectKind::DirectionalLight(_) => (icons::SUN, kind::LIGHT),
        ObjectKind::AmbientLight(_) => (icons::SUN_DIM, kind::LIGHT),
        ObjectKind::HeightFog(_) => (icons::CLOUD_FOG, kind::SKY),
        ObjectKind::Sound(_) => (icons::SPEAKER_HIGH, kind::SOUND),
        ObjectKind::SoundZone(_) => (icons::WAVES, kind::SOUND),
        ObjectKind::Sky(_) => (icons::MOON, kind::SKY),
        ObjectKind::Clouds(_) => (icons::CLOUD, kind::SKY),
        ObjectKind::Particles(_) => (icons::SPARKLE, kind::EFFECT),
        ObjectKind::PostProcessVolume(_) => (icons::BOUNDING_BOX, kind::EFFECT),
        ObjectKind::BakeBounds(_) => (icons::BOUNDING_BOX, kind::LIGHT),
        ObjectKind::NavigationBounds(_) => (icons::FOOTPRINTS, kind::CHARACTER),
        ObjectKind::Player => (icons::GAME_CONTROLLER, kind::CHARACTER),
        ObjectKind::Mannequin => (icons::PERSON, kind::CHARACTER),
        ObjectKind::Tv { .. } => (icons::TELEVISION, kind::MODEL),
        ObjectKind::Camera(_) => (icons::SECURITY_CAMERA, kind::MODEL),
        ObjectKind::SequencePlayer(_) => (icons::FILM_STRIP, kind::LEVEL),
        ObjectKind::Panel(_) => (icons::LAYOUT, kind::MODEL),
        ObjectKind::Empty => (icons::LIGHTNING, kind::EVENT),
        _ if has_actor => (icons::LIGHTNING, kind::EVENT),
        ObjectKind::Model { .. } => (icons::CUBE, kind::MODEL),
        ObjectKind::Primitive { .. } => (icons::SHAPES, kind::SHAPE),
    }
}

/// The folder "Sort loose objects" chooses.
pub fn group_of(data: &LevelObjectData) -> &'static str {
    match &data.kind {
        ObjectKind::PointLight { .. } | ObjectKind::SpotLight { .. } | ObjectKind::DirectionalLight(_) | ObjectKind::AmbientLight(_) | ObjectKind::BakeBounds(_) => "Lights",
        ObjectKind::Sound(_) | ObjectKind::SoundZone(_) => "Sounds",
        ObjectKind::Sky(_) | ObjectKind::Clouds(_) | ObjectKind::HeightFog(_) | ObjectKind::Particles(_) | ObjectKind::PostProcessVolume(_) => {
            "Sky and effects"
        }
        ObjectKind::Player | ObjectKind::Mannequin | ObjectKind::NavigationBounds(_) => "Characters",
        ObjectKind::Empty | ObjectKind::SequencePlayer(_) => "Events",
        _ if data.actor.is_some() => "Events",
        ObjectKind::Model { .. } | ObjectKind::Tv { .. } | ObjectKind::Camera(_) | ObjectKind::Panel(_) => "Props",
        ObjectKind::Primitive { .. } if data.physics.is_some() => "Props",
        ObjectKind::Primitive { .. } => "Building",
    }
}

/// All folders: the level's own, those of its objects, and the ones around them.
fn all_folders<'a>(paths: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut all = BTreeSet::new();
    for mut path in paths {
        while !path.is_empty() {
            all.insert((path.to_lowercase(), path.to_owned()));
            path = parent(path);
        }
    }
    all.into_iter().map(|(_, path)| path).collect()
}

/// A name nobody has yet: "Lamp", "Lamp 2", "Lamp 3"…
pub fn free_name(wanted: &str, taken: impl Fn(&str) -> bool) -> String {
    if !taken(wanted) {
        return wanted.to_owned();
    }
    let stem = wanted.trim_end_matches(|c: char| c.is_ascii_digit()).trim_end();
    let stem = if stem.is_empty() { wanted } else { stem };
    (2..).map(|i| format!("{stem} {i}")).find(|name| !taken(name)).unwrap_or_default()
}

// ---------------------------------------------------------------------------
// Panel
// ---------------------------------------------------------------------------

struct View<'a> {
    items: &'a [Item],
    folders: &'a [String],
    parts: &'a dyn Fn(Entity) -> Vec<Item>,
    editing: bool,
    /// Lowercase; while searching, every folder with a match is open.
    search: String,
    action: Option<Action>,
    /// The objects in the order they're shown, for selecting with Shift.
    rows: Vec<Entity>,
    /// A clicked object, and what it does to the selection.
    clicked: Option<(Entity, Click)>,
}

#[derive(Clone, Copy, PartialEq)]
enum Click {
    Only,
    /// Ctrl
    Toggle,
    /// Shift: everything from the main one to here.
    UpTo,
}

fn check_folder(name: &str) -> Option<String> {
    let name = name.trim().replace('/', "-");
    (!name.is_empty()).then_some(name)
}

/// The text field that replaces a row while it's being renamed.
fn rename_field(ui: &mut egui::Ui, depth: usize, text: &mut String) -> Option<bool> {
    let field = ui
        .horizontal(|ui| {
            ui.add_space(depth as f32 * 14.0 + 38.0);
            ui.add(egui::TextEdit::singleline(text).desired_width(f32::INFINITY))
        })
        .inner;
    if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        return Some(false);
    }
    if field.lost_focus() {
        return Some(true);
    }
    if !field.has_focus() {
        field.request_focus();
        // Type over the old name.
        if let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), field.id) {
            let all = egui::text::CCursorRange::two(
                egui::text::CCursor::new(0),
                egui::text::CCursor::new(text.chars().count()),
            );
            state.cursor.set_char_range(Some(all));
            state.store(ui.ctx(), field.id);
        }
    }
    None
}

impl<'v> View<'v> {
    fn matches(&self, item: &Item) -> bool {
        self.search.is_empty()
            || item.name.to_lowercase().contains(&self.search)
            || item.folder.to_lowercase().contains(&self.search)
    }

    /// The objects attached to `entity`, listed under it.
    fn attached_to(&self, entity: Entity) -> impl Iterator<Item = &'v Item> + '_ {
        self.items.iter().filter(move |i| i.under == Some(entity))
    }

    /// It matches the search, or something attached to it does (shown under it).
    fn shows(&self, item: &Item) -> bool {
        self.matches(item) || self.attached_to(item.entity).any(|child| self.shows(child))
    }

    fn count(&self, folder: &str) -> usize {
        let inside = |f: &str| after_move(f, folder, "").is_some();
        self.items.iter().filter(|i| inside(&i.folder) && self.matches(i)).count()
    }

    /// Everything in a folder and the folders in it.
    fn inside(&self, folder: &str) -> Vec<&'v Item> {
        self.items.iter().filter(|i| after_move(&i.folder, folder, "").is_some()).collect()
    }

    /// The whole selection if this object is in it, otherwise only this one.
    fn together(&self, entity: Entity, selected: &Selection) -> Vec<Entity> {
        if !selected.contains(entity) {
            return vec![entity];
        }
        // In the order of the list.
        self.items.iter().filter(|i| i.in_level && selected.contains(i.entity)).map(|i| i.entity).collect()
    }

    /// The eye and the lock at the end of a row.
    fn switches(&mut self, ui: &egui::Ui, row: egui::Rect, hidden: bool, locked: bool, entities: impl Fn(&Self) -> Vec<Entity>) {
        let eye = if hidden { icons::EYE_SLASH } else { icons::EYE };
        let hint = if hidden { "Show" } else { "Hide while editing (H)" };
        if theme::row_switch(ui, row, 0, eye, hidden, hint) {
            self.action = Some(Action::Hide(entities(self), !hidden));
        }
        let lock = if locked { icons::LOCK_SIMPLE } else { icons::LOCK_SIMPLE_OPEN };
        let hint = if locked { "Unlock" } else { "Lock: can't be clicked in the viewport, moved or deleted" };
        if theme::row_switch(ui, row, 1, lock, locked, hint) {
            self.action = Some(Action::Lock(entities(self), !locked));
        }
    }

    /// What was dropped on this folder ("" is the top).
    fn take_drop(&mut self, ui: &egui::Ui, response: &egui::Response, folder: &str, selected: &Selection) {
        if !self.editing {
            return;
        }
        if response.dnd_hover_payload::<Node>().is_some() {
            theme::drop_mark(ui, response.rect);
        }
        if let Some(node) = response.dnd_release_payload::<Node>() {
            match &*node {
                Node::Object(entity) => {
                    let objects = self.together(*entity, selected);
                    self.action = Some(Action::MoveObjects(objects, folder.to_owned()));
                }
                Node::Folder(from) if after_move(folder, from, "").is_none() && parent(from) != folder => {
                    let to = join(folder, file_name(from));
                    self.action = Some(Action::MoveFolder { from: from.clone(), to });
                }
                Node::Folder(_) => {}
            }
        }
    }

    fn contents(
        &mut self,
        ui: &mut egui::Ui,
        outliner: &mut Outliner,
        at: &str,
        depth: usize,
        selected: &mut Selection,
    ) {
        for folder in self.folders.iter().filter(|f| parent(f) == at) {
            self.folder(ui, outliner, folder, depth, selected);
        }
        for item in self.items.iter().filter(|i| i.folder == at && i.under.is_none()) {
            if self.shows(item) {
                self.object(ui, outliner, item, depth, selected);
            }
        }
    }

    fn folder(
        &mut self,
        ui: &mut egui::Ui,
        outliner: &mut Outliner,
        folder: &str,
        depth: usize,
        selected: &mut Selection,
    ) {
        let count = self.count(folder);
        if !self.search.is_empty() && count == 0 {
            return;
        }
        let node = Node::Folder(folder.to_owned());
        if let Some((_, text)) = outliner.renaming.as_mut().filter(|(n, _)| *n == node) {
            if let Some(done) = rename_field(ui, depth, text) {
                let name = check_folder(text);
                outliner.renaming = None;
                let to = name.map(|name| join(parent(folder), &name));
                if let Some(to) = to.filter(|to| done && to != folder) {
                    self.action = Some(Action::MoveFolder { from: folder.to_owned(), to });
                }
            }
            return;
        }
        let open = !self.search.is_empty() || outliner.open.contains(&node);
        // The eye and lock show if it's so for anything in it.
        let inside = self.inside(folder);
        let hidden = inside.iter().any(|i| i.hidden);
        let locked = inside.iter().any(|i| i.locked);
        let row = Row {
            depth,
            open: Some(open),
            icon: if open { icons::FOLDER_OPEN } else { icons::FOLDER },
            color: theme::kind::FOLDER,
            text: file_name(folder),
            note: &count.to_string(),
            selected: outliner.folder.as_deref() == Some(folder) && selected.all().is_empty(),
            faded: hidden && inside.iter().all(|i| i.hidden),
            room: theme::SWITCH_WIDTH * 2.0,
        };
        let (response, arrow) = row.show(ui, egui::Id::new(("outliner", &node)));
        if self.editing && count > 0 {
            self.switches(ui, response.rect, hidden, locked, |view| {
                view.inside(folder).iter().map(|i| i.entity).collect()
            });
        }
        if arrow || response.double_clicked() {
            if !outliner.open.remove(&node) {
                outliner.open.insert(node.clone());
            }
        } else if response.clicked() {
            outliner.folder = Some(folder.to_owned());
            selected.clear();
        }
        if self.editing {
            response.dnd_set_drag_payload(node.clone());
            if response.dragged() {
                theme::drag_label(ui, icons::FOLDER, file_name(folder));
            }
            self.take_drop(ui, &response, folder, selected);
            response.context_menu(|ui| {
                if ui.button(format!("{}  New folder in it", icons::FOLDER_PLUS)).clicked() {
                    self.new_folder(outliner, folder);
                    ui.close_menu();
                }
                if ui.button(format!("{}  Rename", icons::PENCIL_SIMPLE)).clicked() {
                    outliner.renaming = Some((node.clone(), file_name(folder).to_owned()));
                    ui.close_menu();
                }
                let select = egui::Button::new(format!("{}  Select everything in it", icons::SELECTION_ALL));
                if ui.add_enabled(count > 0, select).clicked() {
                    selected.set(self.inside(folder).iter().map(|i| i.entity));
                    outliner.shown = selected.main();
                    ui.close_menu();
                }
                let save = egui::Button::new(format!("{}  Save as asset", icons::PACKAGE));
                let hint = "Everything in it, to place again from Assets";
                if ui.add_enabled(count > 0, save).on_hover_text(hint).clicked() {
                    let entities = self.inside(folder).iter().map(|i| i.entity).collect();
                    self.action = Some(Action::SaveAsset(entities, file_name(folder).to_owned()));
                    ui.close_menu();
                }
                ui.separator();
                if ui
                    .button(format!("{}  Remove folder", icons::TRASH))
                    .on_hover_text("What's in it moves up")
                    .clicked()
                {
                    self.action = Some(Action::RemoveFolder(folder.to_owned()));
                    ui.close_menu();
                }
            });
        }
        if open {
            self.contents(ui, outliner, folder, depth + 1, selected);
        }
    }

    fn new_folder(&mut self, outliner: &mut Outliner, at: &str) {
        let name = free_name("New Folder", |name| self.folders.contains(&join(at, name)));
        let path = join(at, &name);
        let mut around = at;
        while !around.is_empty() {
            outliner.open.insert(Node::Folder(around.to_owned()));
            around = parent(around);
        }
        outliner.search.clear();
        outliner.renaming = Some((Node::Folder(path.clone()), name));
        self.action = Some(Action::NewFolder(path));
    }

    fn object(
        &mut self,
        ui: &mut egui::Ui,
        outliner: &mut Outliner,
        item: &Item,
        depth: usize,
        selected: &mut Selection,
    ) {
        let node = Node::Object(item.entity);
        if let Some((_, text)) = outliner.renaming.as_mut().filter(|(n, _)| *n == node) {
            if let Some(done) = rename_field(ui, depth, text) {
                let name = text.trim().to_owned();
                outliner.renaming = None;
                if done && !name.is_empty() && name != item.name {
                    self.action = Some(Action::Rename(item.entity, name));
                }
            }
            return;
        }
        // Open while searching for what's attached to it.
        let searched = !self.search.is_empty() && self.attached_to(item.entity).any(|child| self.shows(child));
        let open = item.has_parts.then(|| outliner.open.contains(&node) || searched);
        let row = Row {
            depth,
            open,
            icon: item.icon,
            color: item.color,
            text: &item.name,
            note: "",
            selected: selected.contains(item.entity),
            faded: item.hidden,
            room: if item.in_level { theme::SWITCH_WIDTH * 2.0 } else { 0.0 },
        };
        let (response, arrow) = row.show(ui, egui::Id::new(("outliner", &node)));
        if item.in_level {
            self.rows.push(item.entity);
        }
        if item.in_level && self.editing {
            self.switches(ui, response.rect, item.hidden, item.locked, |view| {
                view.together(item.entity, selected)
            });
        }
        if outliner.reveal && selected.main() == Some(item.entity) {
            response.scroll_to_me(None);
            outliner.reveal = false;
        }
        if arrow {
            if !outliner.open.remove(&node) {
                outliner.open.insert(node.clone());
            }
        } else if response.clicked() {
            let keys = ui.input(|i| i.modifiers);
            let click = match (keys.command, keys.shift) {
                _ if !item.in_level => Click::Only,
                (_, true) => Click::UpTo,
                (true, _) => Click::Toggle,
                _ => Click::Only,
            };
            self.clicked = Some((item.entity, click));
        } else if response.secondary_clicked() && !selected.contains(item.entity) {
            self.clicked = Some((item.entity, Click::Only));
        }
        if item.in_level && self.editing {
            if response.double_clicked() && !arrow {
                outliner.renaming = Some((node.clone(), item.name.clone()));
            }
            response.dnd_set_drag_payload(node.clone());
            if response.dragged() {
                let label = match self.together(item.entity, selected).len() {
                    1 => item.name.clone(),
                    count => format!("{count} objects"),
                };
                theme::drag_label(ui, item.icon, &label);
            }
            self.take_attach(ui, &response, item, selected);
            response.context_menu(|ui| self.object_menu(ui, outliner, item, selected));
        } else if item.in_level {
            // A right-click selected it, if it wasn't.
            response.context_menu(|ui| self.playing_menu(ui, selected.all().len()));
        }
        if open == Some(true) {
            for child in self.attached_to(item.entity).filter(|child| self.shows(child)).collect::<Vec<_>>() {
                self.object(ui, outliner, child, depth + 1, selected);
            }
            for part in (self.parts)(item.entity) {
                self.object(ui, outliner, &part, depth + 1, selected);
            }
        }
    }

    /// Objects dropped on this object's row are attached to it, where they are, as
    /// Unreal's Outliner does; not if it's one of them or attached to one of them.
    fn take_attach(&mut self, ui: &egui::Ui, response: &egui::Response, item: &Item, selected: &Selection) {
        let Some(Node::Object(dragged)) = response.dnd_hover_payload::<Node>().as_deref().cloned() else { return };
        let objects = self.together(dragged, selected);
        let mut up = Some(item.entity);
        while let Some(at) = up {
            if objects.contains(&at) {
                return;
            }
            up = self.items.iter().find(|i| i.entity == at).and_then(|i| i.under);
        }
        theme::drop_mark(ui, response.rect);
        if response.dnd_release_payload::<Node>().is_some() {
            self.action = Some(Action::Attach(objects, item.entity));
        }
    }

    /// While playing nothing of the level changes, but what's kept for Stop can.
    fn playing_menu(&mut self, ui: &mut egui::Ui, selected: usize) {
        if selected > 1 {
            ui.label(egui::RichText::new(format!("{selected} objects")).color(theme::TEXT_DIM));
        }
        let keep = crate::menu::MenuCommand::KeepChanges;
        let keys = crate::shortcuts::text(ui.ctx(), crate::shortcuts::Command::Menu(keep));
        let button = egui::Button::new(format!("{}  {}", keep.icon(), keep.label())).shortcut_text(keys);
        if ui.add(button).on_hover_text("As it is now, it stays in the level after Stop").clicked() {
            self.action = Some(Action::Keep);
            ui.close_menu();
        }
    }

    fn object_menu(&mut self, ui: &mut egui::Ui, outliner: &mut Outliner, item: &Item, selected: &Selection) {
        let objects = self.together(item.entity, selected);
        if objects.len() > 1 {
            ui.label(egui::RichText::new(format!("{} objects", objects.len())).color(theme::TEXT_DIM));
        }
        let mut chosen = None;
        let mut entry = |ui: &mut egui::Ui, icon: &str, label: &str, keys: &str, action: Option<Action>| {
            let button = egui::Button::new(format!("{icon}  {label}")).shortcut_text(keys);
            let clicked = ui.add(button).clicked();
            if clicked {
                chosen = action;
                ui.close_menu();
            }
            clicked
        };
        let keymap = crate::shortcuts::keymap(ui.ctx());
        let keys = |command| keymap.text(crate::shortcuts::Command::Menu(command));
        if entry(ui, icons::PENCIL_SIMPLE, "Rename", &keys(crate::menu::MenuCommand::Rename), None) {
            outliner.renaming = Some((Node::Object(item.entity), item.name.clone()));
        }
        entry(ui, icons::COPY, "Duplicate", &keys(crate::menu::MenuCommand::Duplicate), Some(Action::Duplicate(objects.clone())));
        let save = Action::SaveAsset(objects.clone(), item.name.clone());
        entry(ui, icons::PACKAGE, "Save as asset", "", Some(save));
        ui.menu_button(format!("{}  Move to", icons::FOLDER), |ui| {
            egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                for folder in std::iter::once("").chain(self.folders.iter().map(String::as_str)) {
                    let name = if folder.is_empty() { "No folder" } else { folder };
                    if (folder != item.folder || objects.len() > 1) && ui.button(name).clicked() {
                        self.action = Some(Action::MoveObjects(objects.clone(), folder.to_owned()));
                        ui.close_menu();
                    }
                }
            });
        });
        ui.separator();
        let (icon, label) =
            if item.hidden { (icons::EYE, "Show") } else { (icons::EYE_SLASH, "Hide while editing") };
        let keys = if item.hidden { "" } else { "H" };
        entry(ui, icon, label, keys, Some(Action::Hide(objects.clone(), !item.hidden)));
        let (icon, label) =
            if item.locked { (icons::LOCK_SIMPLE_OPEN, "Unlock") } else { (icons::LOCK_SIMPLE, "Lock") };
        entry(ui, icon, label, "", Some(Action::Lock(objects.clone(), !item.locked)));
        ui.separator();
        entry(ui, icons::TRASH, "Delete", "Del", Some(Action::Delete(objects)));
        self.action = chosen.or(self.action.take());
    }
}

fn panel(
    ui: &mut egui::Ui,
    outliner: &mut Outliner,
    items: &[Item],
    folders: &[String],
    parts: &dyn Fn(Entity) -> Vec<Item>,
    selected: &mut Selection,
    pick: &mut Option<ObjectPick>,
    editing: bool,
    keys: bool,
) -> Option<Action> {
    let mut view = View {
        items,
        folders,
        parts,
        editing,
        search: String::new(),
        action: None,
        rows: Vec::new(),
        clicked: None,
    };

    // Selected somewhere else: open its folders and show it.
    if outliner.shown != selected.main() {
        outliner.shown = selected.main();
        if let Some(item) = items.iter().find(|i| Some(i.entity) == selected.main()) {
            // Also the rows of what it's attached to.
            let mut up = item.under;
            while let Some(on) = up {
                outliner.open.insert(Node::Object(on));
                up = items.iter().find(|i| i.entity == on).and_then(|i| i.under);
            }
            let mut folder = item.folder.as_str();
            while !folder.is_empty() {
                outliner.open.insert(Node::Folder(folder.to_owned()));
                folder = parent(folder);
            }
            outliner.reveal = true;
        }
    }

    theme::panel_bar(ui, |ui| {
        ui.menu_button(egui::RichText::new(icons::DOTS_THREE_VERTICAL).size(16.0), |ui| {
            if ui
                .add_enabled(editing, egui::Button::new("Sort loose objects into folders"))
                .on_hover_text("Lights, Sounds, Props and so on. Undo works.")
                .clicked()
            {
                view.action = Some(Action::SortLoose);
                ui.close_menu();
            }
            let any_hidden = items.iter().any(|i| i.hidden);
            let keys = crate::shortcuts::text(ui.ctx(), crate::shortcuts::Command::Menu(crate::menu::MenuCommand::ShowAll));
            let show = egui::Button::new("Show everything hidden").shortcut_text(keys);
            if ui.add_enabled(editing && any_hidden, show).clicked() {
                view.action = Some(Action::ShowAll);
                ui.close_menu();
            }
            ui.separator();
            if ui.button("Open all folders").clicked() {
                outliner.open.extend(folders.iter().cloned().map(Node::Folder));
                ui.close_menu();
            }
            if ui.button("Close all folders").clicked() {
                outliner.open.clear();
                ui.close_menu();
            }
        });
        let button = theme::icon_button(ui, icons::FOLDER_PLUS, "New folder, inside the selected one");
        if button.clicked() && editing {
            let at = outliner.folder.clone().filter(|f| folders.contains(f)).unwrap_or_default();
            view.new_folder(outliner, &at);
        }
    });
    theme::search_field(ui, &mut outliner.search, "Search", f32::INFINITY);
    ui.add_space(2.0);
    view.search = outliner.search.trim().to_lowercase();

    let height = ui.available_height() - 22.0;
    egui::ScrollArea::vertical()
        .auto_shrink(false)
        .max_height(height)
        .show(ui, |ui| {
            let top = ui.cursor().top();
            view.contents(ui, outliner, "", 0, selected);
            // The empty space below: deselect, or drop to take out of a folder.
            let rest = egui::vec2(ui.available_width(), (height - (ui.cursor().top() - top) - 8.0).max(32.0));
            let (_, space) = ui.allocate_exact_size(rest, egui::Sense::click());
            if space.clicked() && ObjectPick::waiting(pick) {
                ObjectPick::click(pick, None);
            } else if space.clicked() {
                selected.clear();
                outliner.folder = None;
            }
            view.take_drop(ui, &space, "", selected);
        });
    // An object picker's eyedropper: a click on a row picks it.
    if let Some((entity, _)) = view.clicked.take_if(|_| ObjectPick::waiting(pick)) {
        ObjectPick::click(pick, Some(entity));
    }
    if ObjectPick::waiting(pick) && ui.rect_contains_pointer(ui.min_rect()) {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
    }
    if let Some((entity, click)) = view.clicked {
        let row = |e: Entity| view.rows.iter().position(|r| *r == e);
        match (click, selected.main().and_then(row), row(entity)) {
            (Click::Toggle, ..) => selected.toggle(entity),
            (Click::UpTo, Some(from), Some(to)) => {
                // The first one stays the main one, so a next Shift+click starts there too.
                selected.add(view.rows[from.min(to)..=from.max(to)].iter().copied());
                selected.add([view.rows[from]]);
            }
            _ => selected.set([entity]),
        }
        outliner.shown = selected.main();
        outliner.folder = None;
    }
    let total = items.iter().filter(|i| i.in_level).count();
    let shown = items.iter().filter(|i| i.in_level && view.matches(i)).count();
    let text = if shown == total { format!("{total} objects") } else { format!("{shown} of {total} objects") };
    let text = match selected.all().len() {
        0 | 1 => text,
        count => format!("{text}, {count} selected"),
    };
    ui.label(egui::RichText::new(text).size(11.5).color(theme::TEXT_DIM));

    // F2 on an object is Actor > Edit > Rename (`menu::menu_shortcuts`); here a
    // folder's, when no object is chosen.
    let object_chosen = items.iter().any(|i| Some(i.entity) == selected.main() && i.in_level);
    let rename = crate::shortcuts::Command::Menu(crate::menu::MenuCommand::Rename);
    let rename_pressed = crate::shortcuts::keymap(ui.ctx()).pressed_in(rename, ui.ctx());
    if editing && keys && !object_chosen && !ui.ctx().wants_keyboard_input() && rename_pressed {
        if let Some(folder) = outliner.folder.clone() {
            outliner.renaming = Some((Node::Folder(folder.clone()), file_name(&folder).to_owned()));
        }
    }
    view.action
}

#[allow(clippy::type_complexity)]
pub fn ui_outliner(
    InMut(ui): InMut<egui::Ui>,
    mut state: ResMut<EditorState>,
    mut commands: Commands,
    mode: Res<State<EngineMode>>,
    folders: Res<LevelFolders>,
    roots: Query<
        (
            Entity,
            &Name,
            Option<&LevelObject>,
            Option<&Folder>,
            Option<&ListOrder>,
            Has<ActorData>,
            Has<Children>,
            (Has<HiddenInEditor>, Has<Locked>, Option<&ChildOf>),
        ),
        // Nor the light probes a bake made (as Unreal's volumetric lightmap): not
        // something to choose.
        (Without<EditorHidden>, Without<Effect>, Without<LightProbe>),
    >,
    unlisted: Query<(), With<EditorHidden>>,
    level: Query<(), With<LevelObject>>,
    names: Query<(Option<&Name>, Has<Children>)>,
    children: Query<&Children>,
    copies: Query<(), With<ModelCopy>>,
) {
    let editing = *mode.get() == EngineMode::Editing;
    let mut found: Vec<_> = roots
        .iter()
        // Helpers of the engine only get in the way while editing.
        .filter(|(_, _, object, ..)| object.is_some() || !editing)
        // What's on something is listed as its part, an object attached to another
        // under that one; not an object game code attached to the player's view, which
        // isn't listed itself.
        .filter(|(_, _, object, .., (_, _, on))| {
            on.is_none_or(|on| object.is_some() && (unlisted.contains(on.parent()) || level.contains(on.parent())))
        })
        .map(|(entity, name, object, folder, order, actor, has_parts, (hidden, locked, on))| {
            let (icon, color) = match object {
                Some(object) => look_of(&object.0, actor),
                None => (icons::CIRCLE_DASHED, theme::TEXT_DIM),
            };
            let item = Item {
                entity,
                name: name.to_string(),
                folder: folder.map(|f| f.0.clone()).unwrap_or_default(),
                icon,
                color,
                has_parts,
                in_level: object.is_some(),
                hidden,
                locked,
                under: on.map(ChildOf::parent).filter(|parent| level.contains(*parent)),
            };
            (object.is_none(), order.copied(), item)
        })
        .collect();
    found.sort_by_key(|(helper, order, item)| (*helper, *order, item.entity));
    let mut items: Vec<Item> = found.into_iter().map(|(_, _, item)| item).collect();
    // What's attached is in the folder of what it's on.
    for i in 0..items.len() {
        let mut top = i;
        for _ in 0..items.len() {
            let Some(up) = items[top].under.and_then(|under| items.iter().position(|o| o.entity == under)) else { break };
            top = up;
        }
        items[i].folder = items[top].folder.clone();
    }
    let used = items.iter().map(|i| i.folder.as_str());
    let folders = all_folders(used.chain(folders.0.iter().map(String::as_str)));

    // Thousands of copies of a mesh aren't listed: Properties has them as one.
    let is_copy = |part: Entity| children.iter_descendants(part).next().is_some_and(|mesh| copies.contains(mesh));
    let parts = |entity: Entity| {
        let parts = children.get(entity).map(|c| c.to_vec()).unwrap_or_default();
        let item = |entity: Entity| {
            let (name, has_parts) = names.get(entity).ok()?;
            Some(Item {
                entity,
                name: name.filter(|name| !name.is_empty()).map_or_else(|| format!("Part {}", entity.index()), |n| n.to_string()),
                folder: String::new(),
                icon: icons::DOT_OUTLINE,
                color: theme::TEXT_DIM,
                has_parts,
                in_level: false,
                hidden: false,
                locked: false,
                under: None,
            })
        };
        // Objects attached to it are listed as such (`Item::under`).
        parts.into_iter().filter(|part| !is_copy(*part) && !level.contains(*part)).filter_map(item).collect()
    };

    let state = &mut *state;
    // F2 is the Content Browser's while it has the keys, the Model tab's for a point, and
    // nothing's while the Data File or Import Settings tab has them.
    let keys = !state.content.has_keys() && !state.data.has_keys() && state.settings_with_keys().is_none();
    let action =
        panel(ui, &mut state.outliner, &items, &folders, &parts, &mut state.selected, &mut state.object_pick, editing, keys);
    if let Some(action) = action {
        commands.queue(move |world: &mut World| apply(world, action));
    }
}

// ---------------------------------------------------------------------------
// What the actions do
// ---------------------------------------------------------------------------

fn set_folder(world: &mut World, entity: Entity, folder: &str) {
    let Ok(mut entity) = world.get_entity_mut(entity) else { return };
    if folder.is_empty() {
        entity.remove::<Folder>();
    } else {
        entity.insert(Folder(folder.to_owned()));
    }
}

fn names_in(world: &mut World) -> HashSet<String> {
    let mut names = world.query_filtered::<&Name, With<LevelObject>>();
    names.iter(world).map(|n| n.to_string()).collect()
}

/// Spawns copies of `objects`, with names nobody has yet, and selects the first.
/// More than one get a folder of their own.
pub fn add_objects(world: &mut World, mut objects: Vec<LevelObjectData>, group: &str) {
    let mut taken = names_in(world);
    let around = world.resource::<EditorState>().outliner.folder.clone().unwrap_or_default();
    let folder = if objects.len() > 1 {
        let mut folders = world.query::<&Folder>();
        let used: HashSet<String> = folders.iter(world).map(|f| f.0.clone()).collect();
        join(&around, &free_name(group, |name| used.contains(&join(&around, name))))
    } else {
        around
    };
    let mut renamed = Vec::new();
    for object in &mut objects {
        let name = free_name(&object.name, |name| taken.contains(name));
        renamed.push((std::mem::replace(&mut object.name, name.clone()), name.clone()));
        taken.insert(name);
        if object.folder.is_empty() {
            object.folder.clone_from(&folder);
        }
    }
    attach_to_renamed(&mut objects, &renamed);
    let mut added = Vec::new();
    for object in &objects {
        added.push(spawn_object(world, object));
        if object.static_geometry {
            // New geometry has no baked light yet.
            world.resource_mut::<nos_engine::bake::BakeCountdown>().0 = Some(3);
        }
    }
    // The first one last, as the main one.
    added.reverse();
    let state = &mut *world.resource_mut::<EditorState>();
    state.selected.set(added);
    state.level_has_keys();
}

/// Objects added together whose names changed (`renamed`, from and to): one attached to
/// another of them is attached to that one's copy, not to the object it was copied from,
/// and what its game components name of the others is their copies.
fn attach_to_renamed(objects: &mut [LevelObjectData], renamed: &[(String, String)]) {
    let new_name = |name: &str| renamed.iter().find(|(from, _)| from == name).map(|(_, to)| to.clone());
    for object in objects {
        for components in object.game_component_maps_mut() {
            nos_engine::game_state::rename_objects(components, &new_name);
        }
        let Some(attach) = &mut object.attach else { continue };
        if let Some(to) = new_name(&attach.to) {
            attach.to = to;
        }
    }
}

/// Copies next to the originals, which end up selected. A copy of something attached
/// to another that's copied too is attached to that one's copy.
pub fn duplicate(world: &mut World, entities: &[Entity]) {
    let mut taken = names_in(world);
    let mut copies = Vec::new();
    // What game components name by name, so those copied together name each other's copies.
    let names = nos_engine::game_state::ObjectNames::of_level(world);
    let mut all: Vec<LevelObjectData> = entities.iter().filter_map(|e| object_data_named(world.get_entity(*e).ok()?, &names)).collect();
    let mut renamed = Vec::new();
    for data in &mut all {
        let name = free_name(&data.name, |name| taken.contains(name));
        renamed.push((std::mem::replace(&mut data.name, name.clone()), name.clone()));
        taken.insert(name);
    }
    attach_to_renamed(&mut all, &renamed);
    for mut data in all {
        // Not in the same place, or it would look as if nothing happened; one on a copy
        // moves with that.
        let on_a_copy = data.attach.as_ref().is_some_and(|a| renamed.iter().any(|(_, to)| *to == a.to));
        if !on_a_copy {
            data.transform.translation[0] += 0.5;
        }
        (data.hidden_in_editor, data.locked) = (false, false);
        copies.push(spawn_object(world, &data));
        if data.static_geometry {
            world.resource_mut::<nos_engine::bake::BakeCountdown>().0 = Some(3);
        }
    }
    if !copies.is_empty() {
        world.resource_mut::<EditorState>().selected.set(copies);
    }
}

/// Attaches `objects` to `to` where they are, as Unreal's Outliner does when they're
/// dropped on its row (`KeepWorldTransform`), or lets go of them where they are for
/// none. Not one that's a character, nor `to` itself or what's attached to one of them
/// (a toast says so).
pub fn attach_objects(world: &mut World, objects: &[Entity], to: Option<Entity>) {
    let target = match to {
        Some(to) => match world.get::<Name>(to) {
            Some(name) => Some(LevelAttach::to(name.as_str())),
            None => return,
        },
        None => None,
    };
    let mut refused = Vec::new();
    for &object in objects {
        let Some(mut data) = world.get_entity(object).ok().and_then(object_data) else { continue };
        if data.attach.as_ref().map(|a| &a.to) == target.as_ref().map(|t| &t.to) {
            continue;
        }
        let character = matches!(data.kind, ObjectKind::Player);
        let place = if character && target.is_some() { None } else { place_kept_attached(world, object, target.as_ref()) };
        let Some(place) = place else {
            refused.push(data.name);
            continue;
        };
        data.attach = target.clone();
        data.transform = (&place).into();
        apply_object(world, object, &data);
    }
    if let (Some(first), Some(to)) = (refused.first(), &target) {
        let what = if refused.len() == 1 { first.clone() } else { format!("{} objects", refused.len()) };
        world.resource_mut::<EditorState>().toasts.fail(format!("{what} can't be attached to {}", to.to));
    }
}

/// All but the locked ones.
pub fn delete(world: &mut World, entities: &[Entity]) {
    let mut locked = 0;
    for entity in entities {
        // One may have been part of another.
        let Ok(object) = world.get_entity(*entity) else { continue };
        if object.contains::<Locked>() {
            locked += 1;
            continue;
        }
        // What's attached to it stays, let go of where it is.
        despawn_object(world, *entity, true);
        world.resource_mut::<EditorState>().selected.remove(*entity);
    }
    if locked > 0 {
        let what = if locked == 1 { "1 object is".into() } else { format!("{locked} objects are") };
        world.resource_mut::<EditorState>().toasts.fail(format!("{what} locked. Unlock in the Scene panel to delete"));
    }
}

fn apply(world: &mut World, action: Action) {
    if matches!(action, Action::Keep) {
        return crate::menu::run(world, crate::menu::MenuCommand::KeepChanges); // nothing if play stopped meanwhile
    }
    // Asked in a menu or a name still open as Play started.
    if crate::details::is_playing(world) {
        world.resource_mut::<EditorState>().toasts.fail("Stop playing first");
        return;
    }
    match action {
        // What names it in the level follows (TV > Camera, class fields).
        Action::Rename(entity, name) => crate::references::rename_object(world, entity, &name),
        Action::Duplicate(entities) => duplicate(world, &entities),
        Action::Delete(entities) => delete(world, &entities),
        Action::MoveObjects(entities, folder) => {
            attach_objects(world, &entities, None);
            entities.iter().for_each(|entity| set_folder(world, *entity, &folder));
        }
        Action::Attach(entities, to) => attach_objects(world, &entities, Some(to)),
        Action::Hide(entities, hidden) => set_hidden(world, &entities, hidden),
        Action::Lock(entities, locked) => set_locked(world, &entities, locked),
        Action::ShowAll => show_all(world),
        Action::NewFolder(path) => {
            world.resource_mut::<EditorState>().outliner.folder = Some(path.clone());
            world.resource_mut::<LevelFolders>().0.push(path);
        }
        Action::MoveFolder { from, to } => move_folder(world, &from, &to),
        Action::RemoveFolder(path) => move_folder(world, &path, parent(&path)),
        Action::SortLoose => {
            let mut objects = world.query_filtered::<Entity, (With<LevelObject>, Without<Folder>)>();
            let loose: Vec<Entity> = objects.iter(world).collect();
            for entity in loose {
                if let Some(data) = object_data(world.entity(entity)) {
                    set_folder(world, entity, group_of(&data));
                }
            }
        }
        Action::SaveAsset(entities, name) => save_asset(world, &entities, &name),
        Action::Keep => {} // above
    }
}

/// To "" for a folder at the top that goes away.
fn move_folder(world: &mut World, from: &str, to: &str) {
    let correct = |path: &str| {
        after_move(path, from, to).map(|new| new.trim_start_matches('/').to_owned())
    };
    let mut objects = world.query::<(Entity, &Folder)>();
    let moved: Vec<(Entity, String)> =
        objects.iter(world).filter_map(|(e, f)| Some((e, correct(&f.0)?))).collect();
    for (entity, folder) in moved {
        set_folder(world, entity, &folder);
    }
    let mut folders = world.resource_mut::<LevelFolders>();
    for folder in &mut folders.0 {
        if let Some(new) = correct(folder) {
            *folder = new;
        }
    }
    folders.0.retain(|f| !f.is_empty());
    folders.0.sort();
    folders.0.dedup();
    let outliner = &mut world.resource_mut::<EditorState>().outliner;
    outliner.open = std::mem::take(&mut outliner.open)
        .into_iter()
        .map(|node| match node {
            Node::Folder(path) => Node::Folder(correct(&path).unwrap_or(path)),
            object => object,
        })
        .collect();
    outliner.folder = outliner.folder.take().map(|f| correct(&f).unwrap_or(f)).filter(|f| !f.is_empty());
}

/// Saves objects as a prefab in the folder the Content Browser shows.
fn save_asset(world: &mut World, entities: &[Entity], name: &str) {
    let mut entities: Vec<Entity> =
        entities.iter().copied().filter(|e| world.get_entity(*e).is_ok()).collect();
    entities.sort_by_key(|e| world.get::<ListOrder>(*e).copied());
    let names = nos_engine::game_state::ObjectNames::of_level(world);
    let mut objects: Vec<_> = entities.iter().filter_map(|e| object_data_named(world.entity(*e), &names)).collect();
    // One attached to something left out is kept where it is, attached to nothing.
    for (entity, i) in entities.iter().zip(0..objects.len()) {
        if objects[i].attach.is_some() && !nos_engine::level::attached_among(&objects[i], &objects) {
            let place = place_kept_attached(world, *entity, None).unwrap_or_else(|| Transform::from(&objects[i].transform));
            (objects[i].attach, objects[i].transform) = (None, (&place).into());
        }
    }
    let root = assets_root();
    let safe = |c: char| if c.is_alphanumeric() || " _-()".contains(c) { c } else { '-' };
    let name: String = name.chars().map(safe).collect();
    let mut state = world.resource_mut::<EditorState>();
    let folder = state.content.folder_for_new_files();
    let file = |name: &str| join(&folder, &format!("{name}.{PREFAB_EXTENSION}"));
    let name = free_name(name.trim(), |name| root.join(file(name)).exists());
    let path = file(&name);
    match Prefab::new(objects).save(&root.join(&path)) {
        Ok(()) => {
            state.content.reveal(&path);
            state.toasts.success(format!("Saved {path}"));
        }
        Err(e) => {
            state.toasts.fail(format!("Can't save the asset: {e}"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn world() -> World {
        let mut world = World::new();
        world.init_resource::<EditorState>();
        world.init_resource::<LevelFolders>();
        world.init_resource::<nos_engine::bake::BakeCountdown>();
        world
    }

    fn add(world: &mut World, name: &str, folder: &str) -> Entity {
        let data = LevelObjectData::new(name, Transform::IDENTITY, ObjectKind::Empty).in_folder(folder);
        spawn_object(world, &data)
    }

    fn folder_of(world: &World, entity: Entity) -> &str {
        world.get::<Folder>(entity).map_or("", |f| &f.0)
    }

    /// While playing, an object game code attached to the player's view is listed,
    /// though the view (the editor's camera) isn't, nor the baked light probes; one
    /// on another object is its part.
    #[test]
    fn an_object_on_the_players_view_is_listed() {
        let mut world = world();
        let view = world.spawn((Name::new("Editor Camera"), EditorHidden, Transform::default())).id();
        let (torch, box_, lid) = (add(&mut world, "Torch", ""), add(&mut world, "Crate", ""), add(&mut world, "Lid", ""));
        world.entity_mut(torch).insert(ChildOf(view));
        world.entity_mut(lid).insert(ChildOf(box_));
        world.spawn((Name::new("Light probes (baked)"), LightProbe));
        world.insert_resource(State::new(EngineMode::Playing));
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let mut shown = Vec::new();
        for _ in 0..2 {
            let output = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| world.run_system_cached_with(ui_outliner, ui).unwrap());
            });
            shown = output.shapes.iter().filter_map(|s| match &s.shape {
                egui::Shape::Text(t) => Some(t.galley.text().to_owned()),
                _ => None,
            }).collect();
        }
        let listed = |name: &str| shown.iter().any(|t| t == name);
        assert!(listed("Torch") && listed("Crate"), "{shown:?}");
        assert!(!listed("Editor Camera") && !listed("Lid") && !listed("Light probes (baked)"), "{shown:?}");
    }

    /// A menu or a name still open as Play started changes nothing in the level,
    /// nor saves what's playing as an asset.
    #[test]
    fn nothing_is_done_while_playing() {
        let mut world = world();
        let lamp = add(&mut world, "Lamp", "");
        world.insert_resource(State::new(EngineMode::Playing));
        let actions = [
            Action::Rename(lamp, "Torch".into()),
            Action::NewFolder("Props".into()),
            Action::MoveObjects(vec![lamp], "Props".into()),
            Action::SaveAsset(vec![lamp], "nos_never_saved".into()),
            Action::Delete(vec![lamp]),
        ];
        for action in actions {
            apply(&mut world, action);
            assert!(!std::mem::take(&mut world.resource_mut::<EditorState>().toasts).is_empty(), "said");
        }
        assert_eq!(world.get::<Name>(lamp).unwrap().as_str(), "Lamp");
        assert!(folder_of(&world, lamp).is_empty() && world.resource::<LevelFolders>().0.is_empty());
    }

    #[test]
    fn folders_can_be_renamed_moved_and_removed() {
        let mut world = world();
        let lamp = add(&mut world, "Lamp", "Kitchen/Lights");
        let other = add(&mut world, "Other", "Kitchenette");
        apply(&mut world, Action::NewFolder("Kitchen/Empty".into()));
        apply(&mut world, Action::MoveFolder { from: "Kitchen".into(), to: "Home/Kitchen".into() });
        assert_eq!(folder_of(&world, lamp), "Home/Kitchen/Lights");
        assert_eq!(folder_of(&world, other), "Kitchenette");
        assert_eq!(world.resource::<LevelFolders>().0, ["Home/Kitchen/Empty"]);
        // Contents move up, out of the top folder too.
        apply(&mut world, Action::RemoveFolder("Home/Kitchen".into()));
        assert_eq!(folder_of(&world, lamp), "Home/Lights");
        apply(&mut world, Action::RemoveFolder("Home".into()));
        assert_eq!(folder_of(&world, lamp), "Lights");
        apply(&mut world, Action::RemoveFolder("Lights".into()));
        assert_eq!(folder_of(&world, lamp), "");
        apply(&mut world, Action::SortLoose);
        assert_eq!((folder_of(&world, lamp), folder_of(&world, other)), ("Events", "Kitchenette"));
    }

    #[test]
    fn placed_objects_get_free_names_and_stay_together() {
        let mut world = world();
        add(&mut world, "Lamp", "");
        let lamp = |name: &str| LevelObjectData::new(name, Transform::IDENTITY, ObjectKind::Empty);
        add_objects(&mut world, vec![lamp("Lamp")], "Lamp");
        let first = world.resource::<EditorState>().selected.main().unwrap();
        assert_eq!(world.get::<Name>(first).unwrap().as_str(), "Lamp 2");
        assert_eq!(folder_of(&world, first), "");
        for expected in ["Neon", "Neon 2"] {
            add_objects(&mut world, vec![lamp("Tube"), lamp("Glow")], "Neon");
            let first = world.resource::<EditorState>().selected.main().unwrap();
            assert_eq!(folder_of(&world, first), expected);
        }
    }

    struct Test {
        ctx: egui::Context,
        outliner: Outliner,
        items: Vec<Item>,
        folders: Vec<String>,
        selected: Selection,
        pick: Option<ObjectPick>,
        time: f64,
        modifiers: egui::Modifiers,
    }

    impl Test {
        fn new() -> Self {
            let item = |i: u32, name: &str, folder: &str| Item {
                entity: Entity::from_raw(i),
                name: name.into(),
                folder: folder.into(),
                icon: icons::CUBE,
                color: theme::TEXT,
                has_parts: false,
                in_level: true,
                hidden: false,
                locked: false,
                under: None,
            };
            let ctx = egui::Context::default();
            ctx.set_fonts(theme::fonts());
            let mut test = Self {
                ctx,
                outliner: Outliner::default(),
                items: vec![item(1, "Fridge", "Kitchen"), item(2, "Loose", "")],
                folders: vec!["Attic".into(), "Kitchen".into()],
                selected: Selection::default(),
                pick: None,
                time: 0.0,
                modifiers: default(),
            };
            (0..3).for_each(|_| drop(test.frame(vec![])));
            test
        }

        fn frame(&mut self, events: Vec<egui::Event>) -> (Option<Action>, Vec<(String, egui::Pos2)>) {
            self.time += 0.01;
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(300.0, 600.0))),
                time: Some(self.time),
                modifiers: self.modifiers,
                events,
                ..Default::default()
            };
            let Self { ctx, outliner, items, folders, selected, pick, .. } = self;
            let mut action = None;
            let output = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let new = panel(ui, outliner, items, folders, &|_| vec![], selected, pick, true, true);
                    action = new.or(action.take());
                });
            });
            let texts = output.shapes.iter().filter_map(|shape| match &shape.shape {
                egui::Shape::Text(t) => {
                    Some((t.galley.text().to_owned(), t.pos + t.galley.size() / 2.0))
                }
                _ => None,
            });
            (action, texts.collect())
        }

        fn find(&mut self, text: &str) -> Option<egui::Pos2> {
            self.frame(vec![]).1.iter().find(|(t, _)| t == text).map(|(_, at)| *at)
        }

        fn drag(&mut self, from: egui::Pos2, to: egui::Pos2) -> Option<Action> {
            let modifiers = self.modifiers;
            let button = |pos, pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers,
            };
            self.frame(vec![egui::Event::PointerMoved(from)]);
            self.frame(vec![button(from, true)]);
            for step in [0.3, 0.7, 1.0] {
                self.frame(vec![egui::Event::PointerMoved(from.lerp(to, step))]);
            }
            self.frame(vec![button(to, false)]).0
        }

        fn click(&mut self, at: egui::Pos2) -> Option<Action> {
            self.time += 1.0; // not a double click
            self.drag(at, at)
        }
    }

    #[test]
    fn the_eyedropper_picks_a_row_instead_of_selecting_it() {
        let mut test = Test::new();
        let loose = test.find("Loose").unwrap();
        let on = |choice: u32| Some(ObjectPick { picker: "tv_camera".into(), choices: vec![Entity::from_raw(choice)], ..default() });
        test.pick = on(2);
        test.click(loose);
        assert_eq!(test.pick.as_ref().and_then(|p| p.picked), Some(Entity::from_raw(2)));
        assert!(test.selected.all().is_empty(), "not selected");
        // A row it doesn't take ends it, and isn't selected either.
        test.pick = on(1);
        test.click(loose);
        assert!(test.pick.is_none());
        assert!(test.selected.all().is_empty());
        // Afterwards a click selects again.
        test.click(loose);
        assert_eq!(test.selected.all(), [Entity::from_raw(2)]);
    }

    /// A row dropped on another object's row is attached to it, as in Unreal's Outliner;
    /// not onto itself.
    #[test]
    fn dropped_on_an_object_it_is_attached_to_it() {
        let mut test = Test::new();
        let kitchen = test.find("Kitchen").unwrap();
        test.click(egui::pos2(20.0, kitchen.y));
        let (loose, fridge) = (test.find("Loose").unwrap(), test.find("Fridge").unwrap());
        assert_eq!(test.drag(loose, fridge), Some(Action::Attach(vec![Entity::from_raw(2)], Entity::from_raw(1))));
        assert_eq!(test.drag(loose, loose + egui::vec2(10.0, 0.0)), None, "not onto itself");
    }

    /// The texts of one frame of the whole panel, after another (to settle).
    fn shown(world: &mut World) -> Vec<String> {
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let mut shown = Vec::new();
        for _ in 0..2 {
            let output = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| world.run_system_cached_with(ui_outliner, ui).unwrap());
            });
            shown = output.shapes.iter().filter_map(|s| match &s.shape {
                egui::Shape::Text(t) => Some(t.galley.text().to_owned()),
                _ => None,
            }).collect();
        }
        shown
    }

    /// Attached, an object stays where it is and is listed under what it's on, in that
    /// one's folder (its row opened when it's selected); moved to a folder, it's let
    /// go of where it is. Not attached in a loop.
    #[test]
    fn attached_objects_are_listed_under_what_theyre_on() {
        let mut world = world();
        world.insert_resource(State::new(EngineMode::Editing));
        let place = |name: &str, at: Vec3| LevelObjectData::new(name, Transform::from_translation(at), ObjectKind::Empty);
        let table = spawn_object(&mut world, &place("Table", Vec3::new(2.0, 0.0, 0.0)).in_folder("Kitchen"));
        let lamp = spawn_object(&mut world, &place("Lamp", Vec3::new(2.0, 1.0, 0.0)));
        apply(&mut world, Action::Attach(vec![lamp], table));
        let data = object_data(world.entity(lamp)).unwrap();
        assert_eq!((data.attach, data.transform.translation), (Some(LevelAttach::to("Table")), [0.0, 1.0, 0.0]));
        assert_eq!(world.get::<ChildOf>(lamp).map(ChildOf::parent), Some(table));

        apply(&mut world, Action::Attach(vec![table], lamp));
        assert!(world.get::<ChildOf>(table).is_none(), "not onto what's attached to it");
        assert!(!std::mem::take(&mut world.resource_mut::<EditorState>().toasts).is_empty(), "said");

        world.resource_mut::<EditorState>().selected.set([lamp]);
        let listed = shown(&mut world);
        let at = |name: &str| listed.iter().position(|t| t == name);
        assert!(at("Kitchen") < at("Table") && at("Table") < at("Lamp") && at("Lamp").is_some(), "{listed:?}");

        apply(&mut world, Action::MoveObjects(vec![lamp], "Props".into()));
        let data = object_data(world.entity(lamp)).unwrap();
        assert_eq!((data.attach, data.transform.translation, data.folder.as_str()), (None, [2.0, 1.0, 0.0], "Props"));
    }

    /// Deleting what something's attached to leaves that where it is; duplicated
    /// together, a copy is attached to the other's copy.
    #[test]
    fn deleting_or_duplicating_what_things_are_attached_to() {
        let mut world = world();
        let place = |name: &str, at: Vec3| LevelObjectData::new(name, Transform::from_translation(at), ObjectKind::Empty);
        let table = spawn_object(&mut world, &place("Table", Vec3::new(2.0, 0.0, 0.0)));
        let lamp = spawn_object(&mut world, &LevelObjectData { attach: Some(LevelAttach::to("Table")), ..place("Lamp", Vec3::Y) });
        duplicate(&mut world, &[table, lamp]);
        let copies = world.resource::<EditorState>().selected.all().to_vec();
        let lamp_copy = copies.iter().copied().find(|e| world.get::<Name>(*e).unwrap().as_str() == "Lamp 2").unwrap();
        let data = object_data(world.entity(lamp_copy)).unwrap();
        assert_eq!((data.attach, data.transform.translation), (Some(LevelAttach::to("Table 2")), [0.0, 1.0, 0.0]));

        delete(&mut world, &[table]);
        let data = object_data(world.entity(lamp)).unwrap();
        assert_eq!((data.attach, data.transform.translation), (None, [2.0, 1.0, 0.0]), "let go of, still there");
    }

    /// A game's component naming another object.
    #[derive(Component, Reflect, Default, Clone, Debug, PartialEq)]
    #[reflect(Component, Default)]
    struct Rings {
        bell: Option<Entity>,
    }

    /// Duplicated together, what a copy's game component names of the others is that
    /// one's copy, as what it's attached to; duplicated alone, the object it named.
    #[test]
    fn duplicated_together_a_copy_names_the_others_copy() {
        use nos_engine::game_state::GameStateAppExt;
        App::new().register_game_component::<Rings>();
        let mut world = world();
        let bell = spawn_object(&mut world, &LevelObjectData::new("Bell", Transform::IDENTITY, ObjectKind::Empty));
        let mut rope = LevelObjectData::new("Rope", Transform::IDENTITY, ObjectKind::Empty);
        rope.game_components.insert("Rings".into(), "(bell: Some(\"Bell\"))".into());
        let rope = spawn_object(&mut world, &rope);
        assert_eq!(world.get::<Rings>(rope), Some(&Rings { bell: Some(bell) }));
        let named = |world: &mut World, name: &str| {
            let mut objects = world.query::<(Entity, &Name)>();
            objects.iter(world).find(|(_, own)| own.as_str() == name).map(|(e, _)| e).unwrap()
        };
        duplicate(&mut world, &[rope, bell]);
        let (rope_copy, bell_copy) = (named(&mut world, "Rope 2"), named(&mut world, "Bell 2"));
        assert_eq!(world.get::<Rings>(rope_copy), Some(&Rings { bell: Some(bell_copy) }));
        duplicate(&mut world, &[rope]);
        let third = named(&mut world, "Rope 3");
        assert_eq!(world.get::<Rings>(third), Some(&Rings { bell: Some(bell) }));
        assert_eq!(world.get::<Rings>(rope), Some(&Rings { bell: Some(bell) }), "the first as it was");
    }

    #[test]
    fn fold_select_and_drag_into_a_folder() {
        let mut test = Test::new();
        assert!(test.find("Fridge").is_none(), "folders start closed");
        let kitchen = test.find("Kitchen").unwrap();
        // The folder's arrow.
        test.click(egui::pos2(20.0, kitchen.y));
        let fridge = test.find("Fridge").unwrap();
        test.click(fridge);
        assert_eq!(test.selected.all(), [Entity::from_raw(1)]);

        let (loose, attic) = (test.find("Loose").unwrap(), test.find("Attic").unwrap());
        let moved = Action::MoveObjects(vec![Entity::from_raw(2)], "Attic".into());
        assert_eq!(test.drag(loose, attic), Some(moved));
        let moved = Action::MoveFolder { from: "Attic".into(), to: "Kitchen/Attic".into() };
        assert_eq!(test.drag(attic, kitchen), Some(moved));
        // Out of its folder, into the space below.
        let moved = Action::MoveObjects(vec![Entity::from_raw(1)], String::new());
        assert_eq!(test.drag(fridge, egui::pos2(150.0, 500.0)), Some(moved));
    }

    #[test]
    fn several_with_ctrl_and_shift() {
        let mut test = Test::new();
        let [fridge, loose, oven] = [1, 2, 3].map(Entity::from_raw);
        test.items.push(Item { entity: oven, name: "Oven".into(), ..test.items[0].clone() });
        test.outliner.open.insert(Node::Folder("Kitchen".into()));
        test.frame(vec![]);
        let [on_fridge, on_oven, on_loose] = ["Fridge", "Oven", "Loose"].map(|name| test.find(name).unwrap());

        test.click(on_fridge);
        test.modifiers = egui::Modifiers::SHIFT;
        test.click(on_loose);
        // In the list: Fridge, Oven, Loose. Where it started stays the main one.
        assert_eq!(test.selected.all(), [oven, loose, fridge]);
        test.modifiers = egui::Modifiers::COMMAND | egui::Modifiers::CTRL;
        test.click(on_oven);
        assert_eq!(test.selected.all(), [loose, fridge]);

        // Dragging one takes the others along.
        test.modifiers = default();
        let attic = test.find("Attic").unwrap();
        let moved = Action::MoveObjects(vec![fridge, loose], "Attic".into());
        assert_eq!(test.drag(on_loose, attic), Some(moved));
        // The eye at the end of a row, for an object and for a folder.
        let eye = |row: egui::Pos2| egui::pos2(278.0, row.y);
        let hide = Action::Hide(vec![fridge, loose], true);
        assert_eq!(test.click(eye(on_fridge)), Some(hide));
        let kitchen = test.find("Kitchen").unwrap();
        assert_eq!(test.click(eye(kitchen)), Some(Action::Hide(vec![fridge, oven], true)));
        assert_eq!(test.selected.all(), [loose, fridge], "the eye doesn't select");
        test.click(on_oven);
        assert_eq!(test.selected.all(), [oven]);
    }

    #[test]
    fn several_are_copied_and_deleted_but_not_locked_ones() {
        let mut world = world();
        let [a, b] = ["Lamp", "Lamp 2"].map(|name| add(&mut world, name, "Kitchen"));
        set_locked(&mut world, &[b], true);
        duplicate(&mut world, &[a, b]);
        let copies = world.resource::<EditorState>().selected.all().to_vec();
        let names = copies.iter().map(|e| world.get::<Name>(*e).unwrap().to_string());
        assert_eq!(names.collect::<Vec<_>>(), ["Lamp 3", "Lamp 4"]);
        delete(&mut world, &[a, b, copies[0], copies[1]]);
        assert!(world.get_entity(b).is_ok(), "locked");
        assert!(world.resource::<EditorState>().selected.all().is_empty());
        assert_eq!(names_in(&mut world).len(), 1);
    }

    #[test]
    fn selecting_in_the_viewport_opens_the_folder() {
        let mut test = Test::new();
        test.selected.set([Entity::from_raw(1)]);
        test.frame(vec![]);
        assert!(test.find("Fridge").is_some());
    }

    #[test]
    fn f2_here_renames_a_folder_and_leaves_objects_to_the_actor_menu() {
        let f2 = || egui::Event::Key {
            key: egui::Key::F2,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: default(),
        };
        let mut test = Test::new();
        // An object chosen: Actor > Edit > Rename's (`menu::run`), not done twice here.
        test.selected.set([Entity::from_raw(2)]);
        test.outliner.folder = Some("Attic".into());
        test.frame(vec![f2()]);
        assert_eq!(test.outliner.renaming, None);
        // No object: the chosen folder.
        test.selected.clear();
        test.frame(vec![f2()]);
        assert_eq!(test.outliner.renaming, Some((Node::Folder("Attic".into()), "Attic".into())));
    }

    #[test]
    fn double_click_renames() {
        let mut test = Test::new();
        let loose = test.find("Loose").unwrap();
        test.drag(loose, loose);
        test.drag(loose, loose);
        test.frame(vec![]);
        test.frame(vec![egui::Event::Text("Lamp".into())]);
        let enter = egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: default(),
        };
        let action = test.frame(vec![enter]).0;
        assert_eq!(action, Some(Action::Rename(Entity::from_raw(2), "Lamp".into())));
    }
}
