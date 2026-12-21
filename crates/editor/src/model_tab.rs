//! Models opened in the editor: the **Model** tab, with the open ones in a strip at its
//! top. (Unreal: the Static Mesh Editor and the Skeleton Editor.)
//!
//! - On the left the model as a level shows it (`nos_engine::widget::look`), turned,
//!   moved and zoomed with the mouse, with what a game doesn't draw when asked: what's
//!   solid, its bounds, triangles, bones and points.
//! - On the right what it has and how it's read: the same import settings as in the
//!   Import Settings tab, with the same undo steps (`import_settings`), its parts, its
//!   bones and empties, the points added to it (`points`), and its clips.
//! - Under the picture the chosen clip's timeline, with the events on it (`clips`); the
//!   model stands as the clip has it.
//! - A change counts at once and there's nothing to save, as in Import Settings.
//! - Nothing is drawn or worked out for one that isn't shown.

mod clips;
mod points;

use std::{path::Path, sync::Arc};

use bevy::{ecs::world::CommandQueue, prelude::*, render::camera::CameraProjection};
use bevy_egui::{egui, EguiUserTextures};
use nos_engine::{
    actor::PointPlace,
    anim::ClipPlay,
    detached_view::is_view_detached,
    import::{ClipEvent, ImportSettings, ModelImport, ModelPoint},
    player::is_mouse_captured,
    project::ProjectSettings,
    widget::{
        look::{model_root, part_at, LookedAt, ModelFacts, ModelLook, PlaceOnPart},
        ModelView,
    },
};
use transform_gizmo_egui::{config::GizmoModeKind, Gizmo, GizmoOrientation};

use crate::{
    asset_picker::Library,
    content::{after_move, ContentKind, Placing},
    details::{self, is_playing, Files, Panel},
    details_view::DetailsViewOptions,
    gizmo::{gizmo_at, GizmoSettings},
    import_settings::{self, Shown},
    layout::{EditorLayout, EditorTab},
    menu::MenuCommand,
    property_menu,
    references::is_in,
    shortcuts::{self, Command as Key},
    theme::{self, icons},
    thumbs::Thumbnails,
    ui::{assets_root, EditorHidden, EditorState},
    viewport::ViewportSettings,
};

/// What's drawn with the models besides themselves, the same for all that are open.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ModelShow {
    grid: bool,
    solid: bool,
    bounds: bool,
    triangles: bool,
    bones: bool,
    points: bool,
}

impl Default for ModelShow {
    fn default() -> Self {
        Self { grid: true, solid: false, bounds: false, triangles: false, bones: false, points: true }
    }
}

impl ModelShow {
    fn rows(&mut self) -> [(&mut bool, &'static str, &'static str); 6] {
        [
            (&mut self.grid, "Floor", "The floor's grid: a metre from line to line, or 10 cm or 1 cm for something small"),
            (&mut self.solid, "What's Solid", "What its parts are solid as while playing: what's chosen at Solid As"),
            (&mut self.bounds, "Bounds", "The box around it at rest"),
            (&mut self.triangles, "Triangles", "The edges of its triangles"),
            (&mut self.bones, "Bones", "Its skeleton, also inside it"),
            (&mut self.points, "Points", "The points things can be attached to: those added here, and the file's empties"),
        ]
    }
}

/// What's chosen of a model, in the picture or in a list.
#[derive(Clone, Debug, PartialEq)]
enum Chosen {
    /// One of [`ModelFacts::parts`].
    Part(usize),
    /// A bone or an empty of the file, by its name.
    Place(String),
    /// One of the points added to it.
    Point(usize),
    /// One of the events in its clips.
    Event(usize),
}

/// What the mouse drags in the picture.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Drag {
    /// Not moved far enough yet to be more than a click, and how far it did.
    Press(f32),
    Orbit,
    Pan,
}

/// A model open in the tab.
struct OpenModel {
    /// Its import settings, as its rows show them.
    settings: Shown,
    /// What draws it: a [`ModelView`] with a [`ModelLook`].
    look: Entity,
    /// Its picture, for egui.
    picture: Option<(Handle<Image>, egui::TextureId)>,
    /// What it has; that of before while its file is read again.
    facts: Option<Arc<ModelFacts>>,
    framed: bool,
    chosen: Option<Chosen>,
    /// Its points and events when one of them was chosen, to find that one again.
    points: Vec<ModelPoint>,
    events: Vec<ClipEvent>,
    found: Option<points::Found>,
    /// The clip it's shown in; at rest for none.
    clip: Option<ClipPlay>,
    /// An event is being dragged along the timeline.
    moving: Option<clips::Moving>,
    /// A model shown at the chosen point.
    tried: Option<String>,
    gizmo: Gizmo,
    /// The gizmo is being dragged.
    placing: bool,
    drag: Option<Drag>,
}

/// The models open in the editor.
pub struct OpenModels {
    open: Vec<OpenModel>,
    /// The one shown, of `open`.
    shown: usize,
    show: ModelShow,
    /// The marker and the events of a clip go to whole frames.
    snap: bool,
    search: String,
    /// The tab was clicked last: Undo, Redo and the keys for a chosen point or event are
    /// its own.
    focused: bool,
    /// Edit > Rename: the chosen one's name is typed next.
    ask_name: bool,
}

impl Default for OpenModels {
    fn default() -> Self {
        Self { open: Vec::new(), shown: 0, show: default(), snap: true, search: String::new(), focused: false, ask_name: false }
    }
}

/// The tab's own keys while it has them: not the level's then, nor the game's.
pub const KEYS: [Key; 7] = [
    Key::FocusSelected,
    Key::MoveTool,
    Key::RotateTool,
    Key::WorldOrLocal,
    Key::Menu(MenuCommand::Delete),
    Key::Menu(MenuCommand::Duplicate),
    Key::Menu(MenuCommand::Rename),
];

impl OpenModels {
    fn shown(&self) -> Option<&OpenModel> {
        self.open.get(self.shown)
    }

    /// The model the keys are for, while the tab has them.
    pub fn with_keys(&self) -> Option<&str> {
        self.shown().filter(|_| self.focused).map(|one| one.settings.path.as_str())
    }

    /// The name of the chosen point or event, while the tab has the keys and it can be
    /// changed.
    pub fn point_with_keys(&self) -> Option<String> {
        let one = self.shown().filter(|one| self.focused && one.settings.unreadable.is_none())?;
        let now = one.settings.model();
        match one.chosen {
            Some(Chosen::Point(nth)) => Some(now.points.get(one.point_again(nth, &now.points)?)?.name.clone()),
            Some(Chosen::Event(nth)) => Some(now.events.get(one.event_again(nth, &now.events)?)?.name.clone()),
            _ => None,
        }
    }

    pub fn lose_keys(&mut self) {
        self.focused = false;
    }

    /// The import settings shown of the model at `path`, if it's open.
    pub(crate) fn settings_of(&mut self, path: &str) -> Option<&mut Shown> {
        self.open.iter_mut().map(|one| &mut one.settings).find(|settings| settings.path == path)
    }
}

/// The tab isn't drawn: nothing is drawn for it either. What was typed counts, what's
/// still dragged is dropped.
pub fn not_drawn(world: &mut World) {
    not_drawn_in(world, &assets_root());
}

fn not_drawn_in(world: &mut World, root: &Path) {
    let_go(world, root);
    let models = &mut world.resource_mut::<EditorState>().into_inner().models;
    models.focused = false;
    for one in &mut models.open {
        (one.drag, one.placing, one.moving) = (None, false, None);
    }
    let looks: Vec<Entity> = models.open.iter().map(|one| one.look).collect();
    rest(world, &looks);
}

/// The editor closes, or opens another level: what's typed and isn't written yet is kept.
pub fn keep_typed(world: &mut World) {
    let_go(world, &assets_root());
}

/// Keeps what was changed and isn't written yet, as the tab shows something else now.
fn let_go(world: &mut World, root: &Path) {
    let open = &mut world.resource_mut::<EditorState>().into_inner().models.open;
    let changed: Vec<_> = open.iter_mut().filter_map(|one| Some((one.settings.let_go()?, one.settings.path.clone()))).collect();
    for ((label, settings), path) in changed {
        import_settings::change(world, root, &path, label, &settings);
    }
}

/// These aren't seen: nothing is drawn or worked out for them.
fn rest(world: &mut World, looks: &[Entity]) {
    for look in looks {
        if let Some(mut look) = world.get_mut::<ModelLook>(*look).filter(|look| look.size != UVec2::ZERO) {
            look.size = UVec2::ZERO;
        }
    }
}

/// Opens the model at `path` in `assets/` in the Model tab, or shows it if it's open.
pub fn open(world: &mut World, path: &str) {
    open_in(world, &assets_root(), path);
}

fn open_in(world: &mut World, root: &Path, path: &str) {
    let_go(world, root);
    if world.resource_mut::<EditorState>().models.settings_of(path).is_none() {
        if !matches!(ImportSettings::usual(path), Some(ImportSettings::Model(_))) || !root.join(path).is_file() {
            world.resource_mut::<EditorState>().toasts.fail(format!("{path} isn't a model that's there"));
            return;
        }
        let Some(settings) = Shown::read(root, path, 0.0) else { return };
        let view = ModelView { model: path.to_owned(), ..default() };
        let look = world.spawn((Name::new("Model Tab"), EditorHidden, view, ModelLook { background: theme::bevy_colour(theme::BG_THUMB), accent: theme::bevy_colour(theme::ACCENT), ..default() })).id();
        let one = OpenModel {
            settings,
            look,
            picture: None,
            facts: None,
            framed: false,
            chosen: None,
            points: Vec::new(),
            events: Vec::new(),
            found: None,
            clip: None,
            moving: None,
            tried: None,
            gizmo: Gizmo::default(),
            placing: false,
            drag: None,
        };
        world.resource_mut::<EditorState>().models.open.push(one);
    }
    let state = &mut *world.resource_mut::<EditorState>();
    state.models.shown = state.models.open.iter().position(|one| one.settings.path == path).unwrap_or(0);
    // Shown, it has the keys.
    state.level_has_keys();
    state.content.lose_keys();
    state.models.focused = true;
    state.open_tab = Some(EditorTab::Model);
}

/// Delete, Duplicate or Rename of the Edit and Object menus while the tab has the keys:
/// for its chosen point or event.
pub fn act_on_point(world: &mut World, command: MenuCommand) {
    let models = &mut world.resource_mut::<EditorState>().into_inner().models;
    if models.point_with_keys().is_none() {
        return;
    }
    let one = &mut models.open[models.shown];
    one.find_chosen();
    match (command, &one.chosen) {
        (MenuCommand::Rename, _) => models.ask_name = true,
        (command, Some(_)) => one.act_on_chosen(command),
        _ => {}
    }
}

fn close(world: &mut World, path: &str) {
    let models = &mut world.resource_mut::<EditorState>().into_inner().models;
    let Some(at) = models.open.iter().position(|one| one.settings.path == path) else { return };
    let one = models.open.remove(at);
    if models.shown > at || models.shown == models.open.len() {
        models.shown = models.shown.saturating_sub(1);
    }
    if let (Some((image, _)), Some(mut textures)) = (one.picture, world.get_resource_mut::<EguiUserTextures>()) {
        textures.remove_image(&image);
    }
    world.despawn(one.look);
}

/// After a file or folder was moved or renamed in Assets.
pub fn follow_move(world: &mut World, from: &str, to: &str) {
    let mut moved = Vec::new();
    for one in &mut world.resource_mut::<EditorState>().models.open {
        if let Some(path) = after_move(&one.settings.path, from, to) {
            one.settings.path.clone_from(&path);
            moved.push((one.look, path));
        }
        if let Some(path) = one.tried.as_deref().and_then(|path| after_move(path, from, to)) {
            one.tried = Some(path);
        }
    }
    for (look, path) in moved {
        if let Some(mut view) = world.get_mut::<ModelView>(look) {
            view.model = path;
        }
    }
}

/// Closes those that were deleted: `path`, or in the folder `path`.
pub fn close_deleted(world: &mut World, path: &str) {
    let models = &mut world.resource_mut::<EditorState>().into_inner().models;
    for one in &mut models.open {
        one.tried.take_if(|tried| is_in(tried, path));
    }
    let gone: Vec<String> = models.open.iter().map(|one| one.settings.path.clone()).filter(|one| is_in(one, path)).collect();
    gone.iter().for_each(|one| close(world, one));
}

/// For screenshots: what's shown (`--model-show "solid,bones"`), what's chosen, by its
/// name (`--model-choose`), what's tried on it (`--model-try`), and the clip it's in and
/// its seconds (`--model-clip "Walk,0.4"`).
pub fn set_up(world: &mut World, show: Option<&str>, choose: Option<&str>, tried: Option<&str>, clip: Option<&str>) {
    let models = &mut world.resource_mut::<EditorState>().into_inner().models;
    if let Some(list) = show {
        for (on, name, _) in models.show.rows() {
            *on = list.split(',').any(|one| name.to_lowercase().ends_with(one.trim()));
        }
    }
    let Some(one) = models.open.get_mut(models.shown) else { return };
    one.tried = tried.map(str::to_owned);
    if let Some(clip) = clip {
        let (name, at) = clip.rsplit_once(',').and_then(|(name, at)| Some((name, at.trim().parse().ok()?))).unwrap_or((clip, 0.0));
        one.clip = Some(ClipPlay { at, ..ClipPlay::new(name) });
    }
    let Some(name) = choose else { return };
    let model = one.settings.model();
    let event = model.events.iter().position(|event| event.name == name && one.clip.as_ref().is_some_and(|play| play.clip == event.clip));
    if let Some(nth) = event {
        one.chosen = Some(Chosen::Event(nth));
        return;
    }
    let point = model.points.iter().position(|point| point.name == name);
    let part = || one.facts.as_ref()?.parts.iter().position(|part| part.name == name);
    one.chosen = point.map(Chosen::Point).or_else(|| part().map(Chosen::Part)).or_else(|| Some(Chosen::Place(name.to_owned())));
}

// ---------------------------------------------------------------------------
// The tab
// ---------------------------------------------------------------------------

/// This panel's name for what's kept between frames (`property_menu`, `details_view`).
const PANEL: &str = "model";

/// How wide the side with its settings is at first.
const SIDE: f32 = 330.0;

/// How far the mouse may move in a click, in points.
const CLICK: f32 = 5.0;

/// How near a point in the picture a click chooses it, in points.
const NEAR: f32 = 10.0;

/// What the tab's own buttons do, after it's drawn.
enum Act {
    Show(usize),
    Close(String),
    Reveal,
    Reimport,
    Place,
    StartOver,
}

/// The Model tab.
pub fn model_tab(ui: &mut egui::Ui, world: &mut World) {
    tab_in(ui, world, &assets_root());
}

fn tab_in(ui: &mut egui::Ui, world: &mut World, root: &Path) {
    property_menu::start_frame_of(ui.ctx(), PANEL, || world.get_resource_mut::<bevy_egui::EguiClipboard>()?.get_text());
    let mut models = std::mem::take(&mut world.resource_mut::<EditorState>().models);
    crate::data_assets::take_focus(ui, &mut models.focused);
    let (mut queue, mut act) = (CommandQueue::default(), None);
    let mut change = None;
    let shown = models.shown;
    if models.open.is_empty() {
        ui.add_space(24.0);
        ui.vertical_centered(|ui| ui.weak("No model is open.\nDouble-click one in Assets."));
    } else {
        act = strip(ui, &models);
        let others: Vec<Entity> = models.open.iter().enumerate().filter(|(nth, _)| *nth != shown).map(|(_, one)| one.look).collect();
        rest(world, &others);
        let (focused, show, snap) = (models.focused, &mut models.show, &mut models.snap);
        let one = &mut models.open[shown];
        one.follow(world);
        let time = ui.input(|i| i.time);
        world.resource_mut::<EditorState>().import_settings.look_again(root, &mut one.settings, time);
        one.find_chosen();
        if std::mem::take(&mut models.ask_name) {
            points::ask_name(ui.ctx());
        }
        let before = one.settings.now.clone();
        act = bar(ui, one, show, world).or(act);
        act = notices(ui, one, world).or(act);
        let side = egui::SidePanel::right("model_side").default_width(SIDE).width_range(220.0..=560.0);
        side.frame(egui::Frame::NONE.inner_margin(egui::Margin { left: 8, ..egui::Margin::ZERO })).show_inside(ui, |ui| rows(ui, one, *snap, &mut models.search, world, &mut queue));
        egui::CentralPanel::default().frame(egui::Frame::NONE).show_inside(ui, |ui| {
            one.timeline(ui, snap);
            one.draw(ui, world, show, focused);
        });
        let dragged = one.placing || one.moving.is_some() || import_settings::is_dragging_in(ui);
        one.settings.hold(before, dragged);
        let now = one.settings.model();
        (one.points, one.events) = (now.points, now.events);
        // Once it's let go of.
        let busy = dragged || import_settings::is_typing_in(ui) || ui.input(|i| i.pointer.any_down());
        change = if busy { None } else { one.settings.changed() };
    }
    let path = models.shown().map(|one| one.settings.path.clone()).unwrap_or_default();
    world.resource_mut::<EditorState>().models = models;
    queue.apply(world);
    if let Some((label, settings)) = change {
        import_settings::change(world, root, &path, label, &settings);
    }
    if let Some(act) = act {
        run(world, root, &path, act);
    }
    if let Some(failed) = property_menu::end_frame(ui.ctx()) {
        world.resource_mut::<EditorState>().toasts.fail(failed);
    }
}

fn run(world: &mut World, root: &Path, path: &str, act: Act) {
    match act {
        Act::Show(at) => world.resource_mut::<EditorState>().models.shown = at,
        Act::Close(path) => close(world, &path),
        Act::Reveal => world.resource_mut::<EditorState>().content.reveal(path),
        Act::Reimport => crate::import::reimport_asset(world, path),
        Act::Place => {
            world.resource_mut::<EditorState>().placing = Some(Placing { path: path.to_owned(), pixel: None, animated: false });
            if world.contains_resource::<EditorLayout>() {
                let _ = world.run_system_cached(crate::layout::viewport_to_front);
            }
        }
        Act::StartOver => import_settings::start_over(world, root, path),
    }
}

/// The open ones, the shown one lit.
fn strip(ui: &mut egui::Ui, models: &OpenModels) -> Option<Act> {
    let mut act = None;
    ui.horizontal_wrapped(|ui| {
        for (at, one) in models.open.iter().enumerate() {
            let path = &one.settings.path;
            let name = format!("{}  {}", ContentKind::Model.icon(), crate::content::shown_name(path, Some(ContentKind::Model)));
            let chip = theme::toggle(ui, at == models.shown, name, path);
            if chip.clicked() {
                act = Some(Act::Show(at));
            }
            if chip.middle_clicked() {
                act = Some(Act::Close(path.clone()));
            }
        }
    });
    act
}

/// What's shown, the tools for a point, and what can be done with the model.
fn bar(ui: &mut egui::Ui, one: &mut OpenModel, show: &mut ModelShow, world: &mut World) -> Option<Act> {
    let mut act = None;
    let playing = is_playing(world);
    theme::panel_bar(ui, |ui| {
        if theme::icon_button(ui, icons::X, "Close").clicked() {
            act = Some(Act::Close(one.settings.path.clone()));
        }
        if theme::icon_button(ui, icons::MAGNIFYING_GLASS, "Show in Assets").clicked() {
            act = Some(Act::Reveal);
        }
        if theme::icon_button(ui, icons::DOWNLOAD_SIMPLE, "Reimport: read its file again, from where it was imported if it's still there").clicked() {
            act = Some(Act::Reimport);
        }
        let place = ui.add_enabled_ui(!playing, |ui| theme::icon_button(ui, icons::PLUS, "Place in the level").on_disabled_hover_text("Place in the level: not while playing"));
        if place.inner.clicked() {
            act = Some(Act::Place);
        }
        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            ui.menu_button(format!("{}  Show", icons::EYE), |ui| {
                ui.set_min_width(190.0);
                for (on, name, hint) in show.rows() {
                    ui.checkbox(on, name).on_hover_text(hint);
                }
            })
            .response
            .on_hover_text("What's drawn with the model");
            let whole = shortcuts::with_keys(ui.ctx(), "See all of it", Key::FocusSelected);
            if theme::toggle(ui, false, egui::RichText::new(icons::CORNERS_OUT).size(15.0), &whole).clicked() {
                one.framed = false;
            }
            ui.separator();
            let Some(mut tool) = world.get_resource_mut::<GizmoSettings>() else { return };
            for (kind, icon, hint, command) in [
                (GizmoModeKind::Translate, icons::ARROWS_OUT_CARDINAL, "Move the chosen point", Key::MoveTool),
                (GizmoModeKind::Rotate, icons::ARROW_CLOCKWISE, "Turn the chosen point", Key::RotateTool),
            ] {
                let on = (tool.kind == GizmoModeKind::Rotate) == (kind == GizmoModeKind::Rotate);
                if theme::toggle(ui, on, egui::RichText::new(icon).size(15.0), &shortcuts::with_keys(ui.ctx(), hint, command)).clicked() {
                    tool.kind = kind;
                }
            }
            let whole = tool.orientation == GizmoOrientation::Global;
            let (icon, hint) = match whole {
                true => (icons::GLOBE, "Along the model's axes"),
                false => (icons::CUBE, "Along the point's own axes"),
            };
            if theme::toggle(ui, false, egui::RichText::new(icon).size(15.0), &shortcuts::with_keys(ui.ctx(), hint, Key::WorldOrLocal)).clicked() {
                tool.orientation = other_axes(tool.orientation);
            }
            ui.add(egui::Label::new(egui::RichText::new(&one.settings.path).size(11.5).color(theme::TEXT_DIM)).truncate());
        });
    });
    act
}

fn other_axes(now: GizmoOrientation) -> GizmoOrientation {
    if now == GizmoOrientation::Global { GizmoOrientation::Local } else { GizmoOrientation::Global }
}

/// What's to be known of it before anything else.
fn notices(ui: &mut egui::Ui, one: &OpenModel, world: &World) -> Option<Act> {
    let failed = world.get::<LookedAt>(one.look).is_some_and(|at| at.failed);
    if failed {
        ui.add(egui::Label::new(egui::RichText::new(format!("{}  Its file can't be read, or it has no scene", icons::WARNING)).color(theme::WARNING)).wrap());
    }
    import_settings::notices(ui, world, &one.settings).then_some(Act::StartOver)
}

/// Its settings, its points and clips, and what it has.
fn rows(ui: &mut egui::Ui, one: &mut OpenModel, snap: bool, search: &mut String, world: &mut World, queue: &mut CommandQueue) {
    let mut options = world.get_resource_or_init::<DetailsViewOptions>().clone();
    let project = world.get_resource::<ProjectSettings>().map(|project| project.rendering.clone()).unwrap_or_default();
    let content = &mut world.resource_mut::<EditorState>().into_inner().content;
    let mut files = Files::assets(content);
    let in_browser = content.selected().map(str::to_owned);
    let root = model_root(world, one.look);
    // Thumbnails are drawn while the world is only read.
    let mut thumbs = world.remove_resource::<Thumbnails>();
    let pictures = thumbs.as_mut().zip(world.get_resource::<Assets<Image>>());
    files.library = Library::new(in_browser, pictures);
    let mut commands = Commands::new(queue, world);

    let readable = one.settings.unreadable.is_none();
    let path = one.settings.path.clone();
    let before = one.settings.model();
    let mut model = before.clone();
    ui.add_enabled_ui(readable, |ui| {
        ui.push_id(&path, |ui| {
            details::settings(ui, PANEL, search, &mut options, &files, &mut |panel: &mut Panel| {
                points::rows(panel, one, &mut model, (world, root), &mut commands);
                clips::rows(panel, one, &mut model, snap);
                import_settings::model_rows(panel, &mut model, &project);
                points::file_rows(panel, one);
                parts(panel, one);
                facts(panel, one);
                false
            })
        })
    });
    if model != before {
        one.settings.now = ImportSettings::Model(model);
    }
    drop(files);
    if let Some(thumbs) = thumbs {
        world.insert_resource(thumbs);
    }
    world.get_resource_or_init::<DetailsViewOptions>().set_if_neq(options);
}

fn parts(panel: &mut Panel, one: &mut OpenModel) {
    let Some(facts) = one.facts.clone().filter(|facts| !facts.parts.is_empty()) else { return };
    panel.section("Parts", "meshes materials textures triangles vertices", |ui, _| {
        for (nth, part) in facts.parts.iter().enumerate() {
            let chosen = one.chosen == Some(Chosen::Part(nth));
            let count = format!("{} triangles", grouped(part.triangles));
            // An object with several materials is as many parts.
            let alone = facts.parts.iter().filter(|other| other.name == part.name).count() == 1;
            let name = if alone || part.material.is_empty() { part.name.clone() } else { format!("{}: {}", part.name, part.material) };
            let row = theme::Row { depth: 0, open: None, icon: icons::CUBE, color: theme::kind::MODEL, text: &name, note: &count, selected: chosen, faded: false, room: 0.0 };
            let row = row.show(ui, ui.id().with(("part", nth))).0;
            if row.clicked() {
                one.chosen = (!chosen).then_some(Chosen::Part(nth));
            }
            if chosen {
                let mut line = |text: String| drop(ui.add(egui::Label::new(egui::RichText::new(format!("        {text}")).size(11.5).color(theme::TEXT_DIM)).truncate()));
                line(format!("{} vertices", grouped(part.vertices)));
                line(if part.material.is_empty() { "No material".into() } else { format!("Material {}", part.material) });
                part.textures.iter().for_each(|texture| line(format!("{}  {} × {}", texture.name, texture.size.x, texture.size.y)));
            }
        }
    });
}

fn facts(panel: &mut Panel, one: &OpenModel) {
    let Some(facts) = one.facts.clone() else { return };
    panel.section("About", "size metres triangles vertices bones file", |ui, _| {
        let line = |ui: &mut egui::Ui, name: &str, value: String| {
            ui.label(name);
            ui.add(egui::Label::new(egui::RichText::new(&value).color(theme::TEXT_DIM)).truncate()).on_hover_text(value);
            ui.end_row();
        };
        details::grid(ui, "about model", |ui| {
            let size = facts.high - facts.low;
            line(ui, "Size", format!("{} × {} × {} m", metres(size.x), metres(size.y), metres(size.z)));
            line(ui, "Triangles", grouped(facts.triangles));
            line(ui, "Vertices", grouped(facts.vertices));
            let bones = facts.places.iter().filter(|place| place.bone).count();
            if bones > 0 {
                line(ui, "Bones", bones.to_string());
            }
            if let Some(file) = &facts.file {
                line(ui, "File", bytes(file.bytes));
            }
        });
    });
}

/// 12,345.
pub(crate) fn grouped(number: usize) -> String {
    let digits = number.to_string();
    let mut text = String::new();
    for (nth, digit) in digits.chars().enumerate() {
        if nth > 0 && (digits.len() - nth) % 3 == 0 {
            text.push(',');
        }
        text.push(digit);
    }
    text
}

/// To the centimetre, or three digits of something small.
fn metres(length: f32) -> String {
    if length >= 0.1 || length == 0.0 { format!("{length:.2}") } else { format!("{length:.4}") }
}

pub(crate) fn bytes(size: u64) -> String {
    match size as f64 / 1024.0 {
        _ if size < 1024 => format!("{size} bytes"),
        kb if kb < 1000.0 => format!("{kb:.0} KB"),
        kb => format!("{:.1} MB", kb / 1024.0),
    }
}

// ---------------------------------------------------------------------------
// The picture
// ---------------------------------------------------------------------------

impl OpenModel {
    /// Takes over what's known of it by now, how far its clip has gone on, and its picture.
    fn follow(&mut self, world: &mut World) {
        if let Some((play, now)) = self.clip.as_mut().zip(world.get::<ModelLook>(self.look).and_then(|look| look.clip.as_ref())) {
            if play.clip == now.clip {
                (play.at, play.playing) = (now.at, now.playing);
            }
        }
        let Some(at) = world.get::<LookedAt>(self.look).cloned() else { return };
        if let Some(facts) = at.facts.filter(|facts| !self.facts.as_ref().is_some_and(|known| Arc::ptr_eq(known, facts))) {
            // Another file maybe, with other parts.
            let name = |facts: &ModelFacts, nth: usize| facts.parts.get(nth).map(|part| part.name.clone());
            if let Some(Chosen::Part(nth)) = self.chosen {
                let of_before = self.facts.as_ref().and_then(|known| name(known, nth));
                self.chosen.take_if(|_| name(&facts, nth) != of_before);
            }
            self.facts = Some(facts);
        }
        if self.picture.as_ref().map(|(image, _)| image) != at.picture.as_ref() {
            let Some(mut textures) = world.get_resource_mut::<EguiUserTextures>() else { return };
            if let Some((old, _)) = self.picture.take() {
                textures.remove_image(&old);
            }
            self.picture = at.picture.map(|image| (image.clone(), textures.add_image(image)));
        }
    }

    /// After Undo, Redo or a change from outside: the chosen point or event is the same
    /// one, or none, wherever it is among them now.
    fn find_chosen(&mut self) {
        let now = self.settings.model();
        match self.chosen {
            Some(Chosen::Point(nth)) => self.chosen = self.point_again(nth, &now.points).map(Chosen::Point),
            Some(Chosen::Event(nth)) => self.chosen = self.event_again(nth, &now.events).map(Chosen::Event),
            _ => {}
        }
        (self.points, self.events) = (now.points, now.events);
    }

    fn point_again(&self, nth: usize, now: &[ModelPoint]) -> Option<usize> {
        points::find_again(&self.points, nth, now, |a, b| a.name == b.name)
    }

    fn event_again(&self, nth: usize, now: &[ClipEvent]) -> Option<usize> {
        points::find_again(&self.events, nth, now, |a, b| a.name == b.name && a.clip == b.clip)
    }

    /// Draws it where `ui` has room, and takes the mouse and the keys there.
    fn draw(&mut self, ui: &mut egui::Ui, world: &mut World, show: &ModelShow, focused: bool) {
        let (rect, picture) = ui.allocate_exact_size(ui.available_size(), egui::Sense::click_and_drag());
        let Some(mut look) = world.get::<ModelLook>(self.look).cloned() else { return };
        let pixels = (rect.size() * ui.ctx().pixels_per_point()).round();
        look.size = UVec2::new(pixels.x.max(1.0) as u32, pixels.y.max(1.0) as u32).min(UVec2::splat(8192));
        ui.painter().rect_filled(rect, 0.0, theme::BG_THUMB);
        match &self.picture {
            Some((_, texture)) => drop(ui.painter().image(*texture, rect, egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)), egui::Color32::WHITE)),
            None if world.get::<LookedAt>(self.look).is_none_or(|at| at.failed) => {}
            None => drop(ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, "Reading…", egui::FontId::proportional(13.0), theme::TEXT_DIM)),
        }
        if let (false, Some(facts)) = (self.framed, &self.facts) {
            look.frame(facts.low, facts.high);
            self.framed = true;
        }
        let root = model_root(world, self.look);
        let seen = points::seen(self, world, root, show);
        self.gizmo(ui, world, root, rect, &look);
        self.mouse(ui, world, &picture, &mut look, &seen);
        if focused {
            self.keys(ui, world);
        }
        let model = self.settings.model();
        (look.grid, look.bounds, look.triangles, look.bones) = (show.grid, show.bounds, show.triangles, show.bones);
        look.solid = show.solid.then_some(model.collision);
        // Only a part that's drawn now: not while its file is read again.
        let live = world.get::<LookedAt>(self.look).is_some_and(|at| at.facts.is_some());
        look.part = match (&self.chosen, &self.facts) {
            (Some(Chosen::Part(nth)), Some(facts)) if live => facts.parts.get(*nth).map(|part| part.entity),
            _ => None,
        };
        // (Those of after the mouse and the gizmo.)
        let seen = points::seen(self, world, root, show);
        let chosen = seen.iter().position(|(of, _)| Some(of) == self.chosen.as_ref());
        let on_part = |place: &PointPlace| PlaceOnPart { part: place.part, place: place.on_part };
        look.tried = self.tried.clone().zip(chosen.map(|nth| on_part(&seen[nth].1)));
        look.clip.clone_from(&self.clip);
        points::names(ui, rect, self, &look, &seen);
        // Its gizmo has axes already.
        let with_gizmo = matches!(self.chosen, Some(Chosen::Point(_))) && self.settings.unreadable.is_none();
        look.point = chosen.filter(|_| !with_gizmo);
        look.points = seen.iter().enumerate().filter(|(nth, _)| !(with_gizmo && chosen == Some(*nth))).map(|(_, (_, place))| on_part(place)).collect();
        if let Some(mut at) = world.get_mut::<ModelLook>(self.look) {
            at.set_if_neq(look);
        }
    }

    /// The chosen point's gizmo.
    fn gizmo(&mut self, ui: &egui::Ui, world: &World, root: Option<Entity>, rect: egui::Rect, look: &ModelLook) {
        let was = std::mem::take(&mut self.placing);
        let (Some(Chosen::Point(nth)), Some(root)) = (&self.chosen, root) else { return };
        if self.settings.unreadable.is_some() {
            return; // written over only by Start Over
        }
        let (mut model, as_read) = (self.settings.model(), self.settings.as_read(world));
        let Some(point) = model.points.get_mut(*nth) else { return };
        let Some(place) = points::place(world, root, point, &as_read) else { return };
        let mut tool = world.get_resource::<GizmoSettings>().copied().unwrap_or_default();
        if tool.kind != GizmoModeKind::Rotate {
            tool.kind = GizmoModeKind::Translate; // a point has no size
        }
        let snapping = world.get_resource::<ViewportSettings>().map(|settings| settings.snapping).unwrap_or_default();
        let camera = (look.camera().compute_matrix().inverse(), look.lens().get_clip_from_view());
        let moved = gizmo_at(ui, &mut self.gizmo, &tool, &snapping, rect, camera, &[place]);
        // (Where the mouse is off the plane it drags along, for a moment: still dragged.)
        self.placing = moved.is_some() || was && self.gizmo.is_focused() && ui.input(|i| i.pointer.primary_down());
        if let Some(to) = moved.and_then(|all| all.first().copied()) {
            if points::put(world, root, point, to, &as_read) {
                self.settings.now = ImportSettings::Model(model);
            }
        }
    }

    /// Left or right drags turn the camera around it, the middle button moves it, the
    /// wheel zooms, and a click chooses. Read from the pointer itself, as the gizmo takes
    /// what's under the mouse.
    fn mouse(&mut self, ui: &egui::Ui, world: &World, picture: &egui::Response, look: &mut ModelLook, seen: &[(Chosen, PointPlace)]) {
        use egui::PointerButton::{Middle, Primary, Secondary};
        let rect = picture.rect;
        let pointer = ui.input(|i| i.pointer.clone());
        let over = pointer.hover_pos().filter(|at| rect.contains(*at) && ui.ctx().layer_id_at(*at) == Some(ui.layer_id()));
        if over.is_some() {
            look.zoom(ui.input(|i| i.smooth_scroll_delta.y) / 50.0);
        }
        // The gizmo's, or the edge of the side beside it, or something dragged in. (The
        // gizmo puts a widget of its own under the mouse also where it isn't grabbed.)
        let elses = ui.ctx().dragged_id().is_some_and(|id| id != picture.id && id != ui.id().with("_interaction"));
        if self.placing || elses {
            self.drag = None;
            return;
        }
        let on_gizmo = self.gizmo.is_focused() && matches!(self.chosen, Some(Chosen::Point(_)));
        if over.is_some() && pointer.any_pressed() && !(on_gizmo && pointer.button_pressed(Primary)) {
            self.drag = Some(if pointer.button_pressed(Middle) { Drag::Pan } else { Drag::Press(0.0) });
        }
        let Some(drag) = &mut self.drag else { return };
        let by = pointer.delta();
        if let Drag::Press(moved) = drag {
            *moved += by.length();
            if *moved > CLICK {
                *drag = Drag::Orbit;
            }
        }
        let share = Vec2::new(by.x, by.y) / rect.height().max(1.0);
        match drag {
            Drag::Orbit => look.orbit(share),
            Drag::Pan => look.pan(share),
            Drag::Press(_) => {}
        }
        if [Primary, Secondary, Middle].into_iter().any(|button| pointer.button_down(button)) {
            return;
        }
        let clicked = matches!(self.drag.take(), Some(Drag::Press(_))) && pointer.button_released(Primary);
        if let (true, Some(at)) = (clicked, pointer.interact_pos()) {
            self.chosen = self.under(world, rect, look, seen, at);
        }
    }

    /// What a click at `at` chooses: a point near it, else the part there.
    fn under(&self, world: &World, rect: egui::Rect, look: &ModelLook, seen: &[(Chosen, PointPlace)], at: egui::Pos2) -> Option<Chosen> {
        let far = |place: &PointPlace| look.in_picture(place.now.translation).map(|on| on_screen(rect, on).distance(at));
        let points = seen.iter().filter_map(|(of, place)| Some((of, far(place)?))).filter(|(_, far)| *far < NEAR);
        if let Some((point, _)) = points.min_by(|a, b| a.1.total_cmp(&b.1)) {
            return Some(point.clone());
        }
        let on = (at - rect.min) / rect.size();
        let part = part_at(world, self.look, Vec2::new(on.x, on.y))?;
        self.facts.as_ref()?.parts.iter().position(|one| one.entity == part).map(Chosen::Part)
    }

    /// The keys, while the tab has them and nothing is typed into.
    fn keys(&mut self, ui: &egui::Ui, world: &mut World) {
        // (Once a press, not again while it's held.)
        let repeated = ui.input(|i| i.events.iter().any(|event| matches!(event, egui::Event::Key { pressed: true, repeat: true, .. })));
        if ui.ctx().wants_keyboard_input() || repeated || game_has_keys(world) {
            return;
        }
        let keymap = shortcuts::keymap(ui.ctx());
        let Some(key) = KEYS.into_iter().find(|key| keymap.consume(*key, ui.ctx())) else { return };
        match (key, &self.chosen, world.get_resource_mut::<GizmoSettings>()) {
            (Key::FocusSelected, ..) => self.framed = false,
            (Key::MoveTool, _, Some(mut tool)) => tool.kind = GizmoModeKind::Translate,
            (Key::RotateTool, _, Some(mut tool)) => tool.kind = GizmoModeKind::Rotate,
            (Key::WorldOrLocal, _, Some(mut tool)) => tool.orientation = other_axes(tool.orientation),
            (Key::Menu(MenuCommand::Rename), Some(Chosen::Point(_) | Chosen::Event(_)), _) => points::ask_name(ui.ctx()),
            (Key::Menu(command), ..) => self.act_on_chosen(command),
            _ => {}
        }
    }

    /// Delete or Duplicate of the chosen point or event.
    fn act_on_chosen(&mut self, command: MenuCommand) {
        match (command, self.chosen.clone()) {
            (MenuCommand::Delete, Some(Chosen::Point(nth))) => self.change_points(|points| points::delete(points, nth)),
            (MenuCommand::Duplicate, Some(Chosen::Point(nth))) => self.change_points(|points| points::duplicate(points, nth)),
            (MenuCommand::Delete, Some(Chosen::Event(nth))) => self.change_events(|events| drop(events.remove(nth)), None),
            (MenuCommand::Duplicate, Some(Chosen::Event(nth))) => self.change_events(|events| _ = clips::duplicate(events, nth), Some(nth + 1)),
            _ => {}
        }
    }

    /// Changes its events, which has the one at `chosen` chosen then.
    fn change_events(&mut self, change: impl FnOnce(&mut Vec<ClipEvent>), chosen: Option<usize>) {
        if self.settings.unreadable.is_some() {
            return;
        }
        let mut model = self.settings.model();
        change(&mut model.events);
        self.chosen = chosen.filter(|nth| *nth < model.events.len()).map(Chosen::Event);
        self.events.clone_from(&model.events);
        self.settings.now = ImportSettings::Model(model);
    }

    fn change_points(&mut self, change: impl FnOnce(&mut Vec<ModelPoint>) -> Option<usize>) {
        if self.settings.unreadable.is_some() {
            return;
        }
        let mut model = self.settings.model();
        self.chosen = change(&mut model.points).map(Chosen::Point);
        self.points.clone_from(&model.points);
        self.settings.now = ImportSettings::Model(model);
    }
}

/// Whether the keys are the game's that plays, however the tab was clicked before: it has
/// the mouse.
fn game_has_keys(world: &World) -> bool {
    is_mouse_captured(world) && !is_view_detached(world)
}

/// A place of the picture ([`ModelLook::in_picture`]) drawn in `rect`.
fn on_screen(rect: egui::Rect, at: Vec2) -> egui::Pos2 {
    rect.min + egui::vec2(at.x, at.y) * rect.size()
}

#[cfg(test)]
#[path = "model_tab/tests.rs"]
mod tests;
