//! Materials opened in the editor: the **Material** tab, with the open ones in a strip at its
//! top. (Unreal: the Material Editor, its preview viewport and Details.)
//!
//! - On the left a preview: a sphere, a cube, a plane, or the model of an object of the level
//!   that shows it, as the engine draws it (`nos_engine::widget::look`, with the material
//!   in its slots), turned, moved and zoomed with the mouse as in the Model tab, lit per
//!   vertex or per pixel whatever the level is (the bar's two dropdowns).
//! - On the right every setting in groups (`details::material_file_rows`), the parameters
//!   it names for its instances (`details::material_parameter_rows`), its physics material
//!   (`details::material_physics_rows`; an instance's own with a tick box), its texture's memory,
//!   and what uses it. An instance (Unreal: a Material Instance's editor) has its parent
//!   instead, with a link to open it, and its parent's parameters each with a tick box,
//!   unticked ones showing the parent's value greyed (`details::material_instance_rows`).
//! - Built from blocks (Use Blocks in its bar; Unreal: the Material Editor's graph), the
//!   blocks are in the middle, the preview over the settings (`material_blocks`), and the side has
//!   the chosen block's settings over those its blocks don't make.
//! - A change shows at once, in the preview and in the level (the engine's copy of the file
//!   is changed as it's edited), and is written to its file once it's let go of; Undo and
//!   Redo are its own while it has the keys. A file changed outside is read again.
//! - A material's Kind (Unreal: Material Domain) makes it a screen effect, previewed over the
//!   picture of the shape, or a widget's picture, previewed on a plane facing the camera; a
//!   block group (Unreal: a Material Function) opens here too, its first output previewed
//!   as a colour. A Group block's pins are its group's as the group is now.
//! - Nothing is drawn for one that isn't shown.

use std::{collections::BTreeMap, path::Path, time::SystemTime};

use bevy::{asset::LoadState, ecs::world::CommandQueue, prelude::*};
use bevy_egui::{egui, EguiUserTextures};
use nos_engine::{
    level::{write_safely, LevelObject, Shape},
    material::{
        graph::{self, Compiled, MaterialGraph},
        Found, MaterialAsset, MaterialCost, MaterialKind, MaterialSlots, ParentTrouble, Resolved, BLOCK_GROUP_EXTENSION, MATERIAL_EXTENSION, SHAPE_SLOT,
    },
    render::lighting::LightingMethod,
    widget::{
        look::{LookedAt, ModelLook},
        ModelView,
    },
};

use crate::{
    asset_picker::{dropdown_button, dropdown_menu, Library},
    content::{after_move, copy_name, file_name, join, shown_name, ContentKind},
    details::{self, Files, Panel},
    details_view::DetailsViewOptions,
    layout::EditorTab,
    material_blocks::{self, GraphView},
    model_tab::bytes,
    property_menu,
    references::{describe, is_in, referencers},
    shortcuts::{self, Command as Key},
    theme::{self, icons},
    thumbs::Thumbnails,
    ui::{assets_root, EditorHidden, EditorState},
};

/// How many undo steps each keeps.
const STEPS: usize = 200;

/// How often the open ones' files are looked at, in seconds.
const LOOK_EVERY: f64 = 1.0;

/// This panel's name for what's kept between frames (`property_menu`, `details_view`).
const PANEL: &str = "material";

/// How wide the side with its settings is at first.
const SIDE: f32 = 340.0;

/// How tall the preview is at first, over the settings of a material of blocks.
const PREVIEW: f32 = 260.0;

/// How far the mouse may move in a click, in points.
const CLICK: f32 = 5.0;

/// What the preview shows the material on.
#[derive(Clone, Debug, PartialEq)]
pub enum Preview {
    Sphere,
    Cube,
    Plane,
    /// The model of an object of the level that shows it: its file, and the files its slots
    /// show (this one among them).
    Model { model: String, slots: BTreeMap<String, String> },
}

impl Preview {
    fn name(&self) -> String {
        match self {
            Self::Sphere => "Sphere".into(),
            Self::Cube => "Cube".into(),
            Self::Plane => "Plane".into(),
            Self::Model { model, .. } => shown_name(model, Some(ContentKind::Model)),
        }
    }

    fn icon(&self) -> &'static str {
        match self {
            Self::Sphere => icons::SPHERE,
            Self::Cube => icons::CUBE,
            Self::Plane => icons::SQUARE,
            Self::Model { .. } => icons::CUBE_FOCUS,
        }
    }

    fn shape(&self) -> Option<Shape> {
        match self {
            Self::Sphere => Some(Shape::Sphere { radius: 0.5 }),
            Self::Cube => Some(Shape::Cuboid { size: [0.8; 3] }),
            Self::Plane => Some(Shape::Plane { size: [1.4; 2], subdivisions: 8 }),
            Self::Model { .. } => None,
        }
    }
}

/// What the mouse drags in the picture.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Drag {
    Press(f32),
    Orbit,
    Pan,
}

/// A material open in the tab.
struct OpenMaterial {
    /// Its path in `assets/`.
    path: String,
    now: MaterialAsset,
    /// As its file was when it was last read or written.
    saved: MaterialAsset,
    /// Its file when it was last read or written, and when it was last looked at.
    stamp: Option<SystemTime>,
    looked: f64,
    /// Why its file can't be read now (what's shown is as it was).
    unreadable: Option<String>,
    undo: Vec<(String, MaterialAsset)>,
    redo: Vec<(String, MaterialAsset)>,
    /// As it was before the change being dragged or typed.
    held: Option<MaterialAsset>,
    /// The engine's copy of its file, which the level and the preview show.
    file: Option<Handle<MaterialAsset>>,
    /// What draws its preview: a [`ModelView`] with a [`ModelLook`].
    look: Entity,
    picture: Option<(Handle<Image>, egui::TextureId)>,
    preview: Preview,
    lighting: LightingMethod,
    framed: bool,
    drag: Option<Drag>,
    /// What used it as it was opened: a name and more about it.
    used_by: Vec<(String, String)>,
    /// How its blocks are seen, if it's built from them.
    blocks: GraphView,
    /// Its kind as it's drawn: an instance's its parent's ([`kind_drawn`]).
    kind: MaterialKind,
}

/// The materials open in the editor.
#[derive(Default)]
pub struct OpenMaterials {
    open: Vec<OpenMaterial>,
    /// The one shown, of `open`.
    shown: usize,
    search: String,
    /// The tab was clicked last: Undo and Redo are its own.
    focused: bool,
}

impl OpenMaterials {
    fn shown(&self) -> Option<&OpenMaterial> {
        self.open.get(self.shown)
    }

    /// The material the keys are for, while the tab has them.
    pub fn with_keys(&self) -> Option<&str> {
        self.shown().filter(|_| self.focused).map(|one| one.path.as_str())
    }

    pub fn lose_keys(&mut self) {
        self.focused = false;
    }

    /// What Undo and Redo would take back or do again, while the tab has the keys.
    pub fn steps(&self) -> (Option<String>, Option<String>) {
        let Some(one) = self.shown().filter(|_| self.focused) else { return default() };
        (one.undo.last().map(|(label, _)| label.clone()), one.redo.last().map(|(label, _)| label.clone()))
    }
}

/// Writes `material` into a new file in `folder` called `name` (a free name if that's
/// taken). Gives its path.
pub(crate) fn write_new(root: &Path, folder: &str, name: &str, material: &MaterialAsset) -> Result<String, String> {
    // What Windows doesn't take in a file's name.
    let name: String = name.chars().map(|c| if "<>:\"/\\|?*".contains(c) || c.is_control() { ' ' } else { c }).collect();
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    let name = if name.is_empty() { "New Material".to_owned() } else { name };
    // A block group's file has its own ending.
    let ending = if material.kind == MaterialKind::BlockGroup { BLOCK_GROUP_EXTENSION } else { MATERIAL_EXTENSION };
    let first = join(folder, &format!("{name}.{ending}"));
    let taken = |path: &str| root.join(path).exists();
    let path = if taken(&first) { copy_name(&first, taken) } else { first };
    write_safely(&root.join(&path), material.to_text()).map_err(|why| format!("Can't create {why}"))?;
    Ok(path)
}

/// The tab isn't drawn: nothing is drawn for it. What was typed counts.
pub fn not_drawn(world: &mut World) {
    let_go(world, &assets_root());
    let open = &mut world.resource_mut::<EditorState>().into_inner().materials;
    open.focused = false;
    open.open.iter_mut().for_each(|one| one.drag = None);
    let looks: Vec<Entity> = open.open.iter().map(|one| one.look).collect();
    rest(world, &looks);
}

/// The editor closes, or opens another level: what's typed and isn't written yet is kept.
pub fn keep_typed(world: &mut World) {
    let_go(world, &assets_root());
}

/// Writes what was changed and isn't written yet.
fn let_go(world: &mut World, root: &Path) {
    let state = &mut *world.resource_mut::<EditorState>();
    for one in &mut state.materials.open {
        if let Err(why) = one.finish(root) {
            state.toasts.fail(why);
        }
    }
}

/// These aren't seen: nothing is drawn for them.
fn rest(world: &mut World, looks: &[Entity]) {
    for look in looks {
        if let Some(mut look) = world.get_mut::<ModelLook>(*look).filter(|look| look.size != UVec2::ZERO) {
            look.size = UVec2::ZERO;
        }
    }
}

/// Opens the material at `path` in `assets/` in the Material tab, or shows it if it's open.
/// One that can't be read isn't, and says why.
pub fn open(world: &mut World, path: &str) {
    open_in(world, &assets_root(), path);
}

pub(crate) fn open_in(world: &mut World, root: &Path, path: &str) {
    let_go(world, root);
    if !world.resource::<EditorState>().materials.open.iter().any(|one| one.path == path) {
        let material = match MaterialAsset::load(&root.join(path)) {
            Ok(material) => material,
            Err(why) => {
                world.resource_mut::<EditorState>().toasts.fail(format!("{path} can't be read: {why}"));
                return;
            }
        };
        let file = world.get_resource::<AssetServer>().map(|server| server.load(path.to_owned()));
        let kind = kind_drawn(world, root, path, &material);
        // A widget's picture faces the camera, flat.
        let preview = if kind == MaterialKind::Widget { Preview::Plane } else { Preview::Sphere };
        let lighting = world.get_resource::<nos_engine::render::lighting::ActiveLightingMethod>().map_or_else(default, |method| method.0);
        let look = ModelLook {
            background: theme::bevy_colour(theme::BG_THUMB),
            accent: theme::bevy_colour(theme::ACCENT),
            grid: false,
            shape: preview.shape(),
            materials: BTreeMap::from([(SHAPE_SLOT.to_owned(), path.to_owned())]),
            lighting: Some(lighting),
            ..default()
        };
        // A widget's plane seen from straight in front, as on the screen.
        let look = match kind {
            MaterialKind::Widget => ModelLook { around: 0.0, above: 89.0, ..look },
            _ => look,
        };
        let look = world.spawn((Name::new("Material Tab"), EditorHidden, ModelView::default(), look)).id();
        let used_by = referencers(world, root, path).iter().map(describe).collect();
        let one = OpenMaterial {
            path: path.to_owned(),
            saved: material.clone(),
            now: material,
            stamp: stamp_of(root, path),
            looked: f64::NEG_INFINITY,
            unreadable: None,
            undo: Vec::new(),
            redo: Vec::new(),
            held: None,
            file,
            look,
            picture: None,
            preview,
            lighting,
            framed: false,
            drag: None,
            used_by,
            blocks: GraphView::default(),
            kind,
        };
        world.resource_mut::<EditorState>().materials.open.push(one);
    }
    let state = &mut *world.resource_mut::<EditorState>();
    state.materials.shown = state.materials.open.iter().position(|one| one.path == path).unwrap_or(0);
    // Shown, it has the keys.
    state.level_has_keys();
    state.content.lose_keys();
    state.materials.focused = true;
    state.open_tab = Some(EditorTab::Material);
}

fn close(world: &mut World, root: &Path, path: &str) {
    let_go(world, root);
    let open = &mut world.resource_mut::<EditorState>().into_inner().materials;
    let Some(at) = open.open.iter().position(|one| one.path == path) else { return };
    let one = open.open.remove(at);
    if open.shown > at || open.shown == open.open.len() {
        open.shown = open.shown.saturating_sub(1);
    }
    if let (Some((image, _)), Some(mut textures)) = (one.picture, world.get_resource_mut::<EguiUserTextures>()) {
        textures.remove_image(&image);
    }
    world.despawn(one.look);
}

/// After a file or folder was moved or renamed in Assets: their own paths, and the files
/// their previews show.
pub fn follow_move(world: &mut World, from: &str, to: &str) {
    let root = assets_root();
    let server = world.get_resource::<AssetServer>().cloned();
    for one in &mut world.resource_mut::<EditorState>().materials.open {
        if let Some(path) = after_move(&one.path, from, to) {
            one.path = path;
            one.stamp = stamp_of(&root, &one.path);
            one.file = server.as_ref().map(|server| server.load(one.path.clone()));
        }
        if let Preview::Model { model, slots } = &mut one.preview {
            *model = after_move(model, from, to).unwrap_or_else(|| model.clone());
            slots.values_mut().for_each(|file| *file = after_move(file, from, to).unwrap_or_else(|| file.clone()));
        }
        // Its texture, parent and textures of its values (its file was corrected on the disk).
        for material in [&mut one.now, &mut one.saved] {
            for file in material.files_mut() {
                if let Some(moved) = after_move(file, from, to) {
                    *file = moved;
                }
            }
        }
    }
}

/// Closes those that were deleted: `path`, or in the folder `path`.
pub fn close_deleted(world: &mut World, path: &str) {
    let open = &world.resource::<EditorState>().materials;
    let gone: Vec<String> = open.open.iter().map(|one| one.path.clone()).filter(|one| is_in(one, path)).collect();
    let root = assets_root();
    for one in gone {
        // Nothing is written for it any more.
        if let Some(open) = world.resource_mut::<EditorState>().materials.open.iter_mut().find(|open| open.path == one) {
            open.held = None;
        }
        close(world, &root, &one);
    }
}

/// Undo or Redo of the one shown, while the tab has the keys.
pub fn undo_or_redo(world: &mut World, redo: bool) {
    undo_or_redo_in(world, &assets_root(), redo);
}

pub(crate) fn undo_or_redo_in(world: &mut World, root: &Path, redo: bool) {
    let state = &mut *world.resource_mut::<EditorState>();
    let open = &mut state.materials;
    if !open.focused {
        return;
    }
    let shown = open.shown;
    let Some(one) = open.open.get_mut(shown).filter(|one| one.held.is_none()) else { return };
    let (from, to) = if redo { (&mut one.redo, &mut one.undo) } else { (&mut one.undo, &mut one.redo) };
    let Some((label, material)) = from.pop() else { return };
    to.push((label, std::mem::replace(&mut one.now, material)));
    if let Err(why) = one.write(root) {
        state.toasts.fail(why);
    }
}

/// For screenshots: what the preview shows (`--material-preview cube`: sphere, cube,
/// plane or model), how it's lit (`--material-lighting pixel`: vertex or pixel), the
/// block chosen in a material of blocks (`--material-block 3`, by its id) and what its
/// settings' search box has (`--material-search physics`).
pub fn set_up(world: &mut World, preview: Option<&str>, lighting: Option<&str>, block: Option<&str>, search: Option<&str>) {
    let models = models_using(world, &world.resource::<EditorState>().materials.shown().map(|one| one.path.clone()).unwrap_or_default());
    let open = &mut world.resource_mut::<EditorState>().into_inner().materials;
    if let Some(search) = search {
        open.search = search.to_owned();
    }
    let Some(one) = open.open.get_mut(open.shown) else { return };
    match preview.map(str::to_lowercase).as_deref() {
        Some("sphere") => one.preview = Preview::Sphere,
        Some("cube") => one.preview = Preview::Cube,
        Some("plane") => one.preview = Preview::Plane,
        Some("model") => one.preview = models.into_iter().next().unwrap_or(Preview::Sphere),
        _ => {}
    }
    match lighting.map(str::to_lowercase).as_deref() {
        Some("pixel" | "per-pixel") => one.lighting = LightingMethod::PerPixel,
        Some("vertex" | "per-vertex") => one.lighting = LightingMethod::PerVertex,
        _ => {}
    }
    if let Some(id) = block.and_then(|id| id.parse().ok()) {
        one.blocks.selected = Some(id);
    }
    one.framed = false;
}

/// When its file was last changed.
fn stamp_of(root: &Path, path: &str) -> Option<SystemTime> {
    std::fs::metadata(root.join(path)).and_then(|meta| meta.modified()).ok()
}

/// The models of the level's objects that show the material at `path`, each once, with the
/// files their slots show: what the preview can show it on.
fn models_using(world: &mut World, path: &str) -> Vec<Preview> {
    let mut found: Vec<Preview> = Vec::new();
    let mut objects = world.query::<(&LevelObject, &MaterialSlots)>();
    for (object, slots) in objects.iter(world) {
        let nos_engine::level::ObjectKind::Model { path: model, .. } = &object.0 else { continue };
        if !slots.0.values().any(|file| file == path) || found.iter().any(|one| matches!(one, Preview::Model { model: m, .. } if m == model)) {
            continue;
        }
        found.push(Preview::Model { model: model.clone(), slots: slots.0.clone() });
    }
    found
}

/// What Undo of a change from `before` to `after` says it takes back.
fn what_changed(before: &MaterialAsset, after: &MaterialAsset) -> &'static str {
    // (Its blocks too, for one that had none.)
    if before.kind != after.kind {
        return "Change Kind";
    }
    if before.graph != after.graph {
        let count = |m: &MaterialAsset| m.graph.as_ref().map_or(0, |g| g.blocks.len());
        let moved_only = |a: &MaterialGraph, b: &MaterialGraph| a.lines == b.lines && a.blocks.iter().zip(&b.blocks).all(|(x, y)| (x.id, &x.kind, &x.parameter) == (y.id, &y.kind, &y.parameter));
        return match (&before.graph, &after.graph) {
            (None, Some(_)) => "Use Blocks",
            _ if count(before) < count(after) => "Add Block",
            _ if count(before) > count(after) => "Remove Block",
            // Only lines gone (Alt+click on a pin): its own step.
            (Some(a), Some(b)) if b.lines.len() < a.lines.len() && b.lines.iter().all(|line| a.lines.contains(line)) => "Break Lines",
            (Some(a), Some(b)) if a.lines != b.lines => "Join Blocks",
            (Some(a), Some(b)) if moved_only(a, b) => "Move Block",
            _ => "Edit Block",
        };
    }
    let changes = [
        (before.parent != after.parent, "Change Parent"),
        (before.parameters != after.parameters, "Edit Parameters"),
        (before.values != after.values, "Edit Parameter Values"),
        (before.colour[..3] != after.colour[..3], "Edit Colour"),
        (before.texture != after.texture, "Change Texture"),
        (before.tiling != after.tiling, "Edit Tiling"),
        (before.scroll != after.scroll, "Edit Moves"),
        (before.glow != after.glow, "Change Glows"),
        (before.glow_brightness != after.glow_brightness, "Edit Glow Brightness"),
        (before.blend != after.blend, "Change Blend"),
        (before.colour[3] != after.colour[3], "Edit Opacity"),
        (before.filter != after.filter, "Change Up Close"),
        (before.vertex_colours != after.vertex_colours, "Change Vertex Colours"),
        (before.both_sides != after.both_sides, "Change Both Sides"),
        (before.roughness != after.roughness, "Edit Roughness"),
        (before.metallic != after.metallic, "Edit Metal"),
        (before.physics_material != after.physics_material, "Change Physics Material"),
    ];
    let mut changed = changes.into_iter().filter(|(changed, _)| *changed);
    match (changed.next(), changed.next()) {
        (Some((_, label)), None) => label,
        _ => "Edit Material",
    }
}

impl OpenMaterial {
    /// Writes it to its file, and keeps that as what was written.
    fn write(&mut self, root: &Path) -> Result<(), String> {
        write_safely(&root.join(&self.path), self.now.to_text()).map_err(|why| format!("Can't write {why}"))?;
        (self.saved, self.stamp, self.unreadable) = (self.now.clone(), stamp_of(root, &self.path), None);
        Ok(())
    }

    /// A change being dragged or typed is over: it's an undo step, written.
    fn finish(&mut self, root: &Path) -> Result<(), String> {
        let Some(before) = self.held.take() else { return Ok(()) };
        if before == self.now {
            return Ok(());
        }
        self.undo.push((what_changed(&before, &self.now).to_owned(), before));
        if self.undo.len() > STEPS {
            self.undo.remove(0);
        }
        self.redo.clear();
        self.write(root)
    }

    /// Its file is looked at now and then: one changed outside is read again, an undo
    /// step. One that can't be read is said, and not written over until it's changed here.
    fn follow(&mut self, root: &Path, time: f64) {
        if time - self.looked < LOOK_EVERY || self.held.is_some() {
            return;
        }
        self.looked = time;
        let stamp = stamp_of(root, &self.path);
        if stamp == self.stamp || stamp.is_none() {
            return;
        }
        self.stamp = stamp;
        match MaterialAsset::load(&root.join(&self.path)) {
            Ok(material) if material != self.now => {
                self.undo.push(("Read Again".into(), std::mem::replace(&mut self.now, material.clone())));
                self.redo.clear();
                (self.saved, self.unreadable) = (material, None);
            }
            Ok(_) => self.unreadable = None,
            Err(why) => self.unreadable = Some(why),
        }
    }

    /// The engine's copy of its file is as it is now: the level and the preview show it.
    fn show(&self, world: &mut World) {
        if let (Some(file), Some(mut files)) = (&self.file, world.get_resource_mut::<Assets<MaterialAsset>>()) {
            if files.get(file).is_some_and(|there| *there != self.now) {
                files.insert(file.id(), self.now.clone());
            }
        }
        let (shape, model, slots) = match &self.preview {
            Preview::Model { model, slots } => (None, model.clone(), slots.clone()),
            other => (other.shape(), String::new(), BTreeMap::from([(SHAPE_SLOT.to_owned(), self.path.clone())])),
        };
        if let Some(mut view) = world.get_mut::<ModelView>(self.look).filter(|view| view.model != model) {
            view.model = model;
        }
        let Some(mut look) = world.get::<ModelLook>(self.look).cloned() else { return };
        (look.shape, look.materials, look.lighting) = (shape, slots, Some(self.lighting));
        // A screen effect: over the picture of what it's shown on.
        look.effects = match self.kind {
            MaterialKind::ScreenEffect => vec![self.path.clone()],
            _ => Vec::new(),
        };
        if let Some(mut at) = world.get_mut::<ModelLook>(self.look) {
            at.set_if_neq(look);
        }
    }

    /// Takes over its picture.
    fn follow_look(&mut self, world: &mut World) {
        let Some(at) = world.get::<LookedAt>(self.look).cloned() else { return };
        if self.picture.as_ref().map(|(image, _)| image) != at.picture.as_ref() {
            let Some(mut textures) = world.get_resource_mut::<EguiUserTextures>() else { return };
            if let Some((old, _)) = self.picture.take() {
                textures.remove_image(&old);
            }
            self.picture = at.picture.map(|image| (image.clone(), textures.add_image(image)));
        }
    }
}

// ---------------------------------------------------------------------------
// The tab
// ---------------------------------------------------------------------------

/// What the tab's own buttons do, after it's drawn.
enum Act {
    Show(usize),
    Close(String),
    Reveal,
    /// Opens this material: an instance's parent.
    Open(String),
    /// Makes an instance of the one shown, beside it, and opens it.
    NewInstance,
}

/// The parent of the instance at `path` as it's drawn now, with what's wrong with its
/// parents (a loop back to it too): from the engine's copies of their files where they're
/// read, so a change in another tab shows at once, else from the disk. None for a plain
/// material.
fn parent_of(world: &World, root: &Path, path: &str, material: &MaterialAsset) -> Option<Resolved> {
    let parent = material.parent.as_ref()?;
    MaterialAsset::instance_of(parent).resolve(path, finder(world, root))
}

/// The kind `material` (the file `path`) is drawn as: an instance's is its parent's.
fn kind_drawn(world: &World, root: &Path, path: &str, material: &MaterialAsset) -> MaterialKind {
    match material.is_instance() {
        true => parent_of(world, root, path, material).map_or(MaterialKind::Surface, |parent| parent.material.kind),
        false => material.kind,
    }
}

/// Finds a material's or group's file: the engine's copy where it's read, so a change in
/// another tab shows at once, else from the disk.
fn finder<'a>(world: &'a World, root: &'a Path) -> impl FnMut(&str) -> Found + 'a {
    let (server, files) = (world.get_resource::<AssetServer>(), world.get_resource::<Assets<MaterialAsset>>());
    move |at: &str| {
        let read = server.zip(files).and_then(|(server, files)| files.get(&server.get_handle::<MaterialAsset>(at)?));
        match read {
            Some(read) => Found::Read(read.clone()),
            None => MaterialAsset::load(&root.join(at)).map_or(Found::Missing, Found::Read),
        }
    }
}

/// What `material`'s blocks make and what's wrong, its groups as they are now; with each
/// block's pins (a Group block's its group's).
fn compiled_of(world: &World, root: &Path, path: &str, material: &MaterialAsset) -> Compiled {
    let plain = MaterialAsset { parent: None, ..material.clone() };
    let resolved = plain.resolve(path, finder(world, root)).map_or(plain, |resolved| resolved.material);
    resolved.compiled_graph().unwrap_or_default()
}

/// The Material tab.
pub fn material_tab(ui: &mut egui::Ui, world: &mut World) {
    tab_in(ui, world, &assets_root());
}

pub(crate) fn tab_in(ui: &mut egui::Ui, world: &mut World, root: &Path) {
    property_menu::start_frame_of(ui.ctx(), PANEL, || world.get_resource_mut::<bevy_egui::EguiClipboard>()?.get_text());
    let mut open = std::mem::take(&mut world.resource_mut::<EditorState>().materials);
    crate::data_assets::take_focus(ui, &mut open.focused);
    let (mut act, mut queue, mut failed, mut written) = (None, CommandQueue::default(), None, None);
    if open.open.is_empty() {
        ui.add_space(24.0);
        ui.vertical_centered(|ui| ui.weak("No material is open.\nDouble-click one in Assets, or make one there: right-click > New Material."));
    } else {
        act = strip(ui, &open);
        let shown = open.shown;
        let others: Vec<Entity> = open.open.iter().enumerate().filter(|(nth, _)| *nth != shown).map(|(_, one)| one.look).collect();
        rest(world, &others);
        let models = models_using(world, &open.open[shown].path);
        let focused = open.focused;
        let one = &mut open.open[shown];
        let saved = one.saved.clone();
        one.follow(root, ui.input(|i| i.time));
        one.follow_look(world);
        let before = one.now.clone();
        act = bar(ui, one, &models).or(act);
        if let Some(why) = &one.unreadable {
            let text = format!("{}  Its file can't be read now: {why}. Shown as it was; a change here writes over it", icons::WARNING);
            ui.add(egui::Label::new(egui::RichText::new(text).color(theme::WARNING)).wrap());
        }
        let side = egui::SidePanel::right("material_side").default_width(SIDE).width_range(240.0..=560.0);
        let side = side.frame(egui::Frame::NONE.inner_margin(egui::Margin { left: 8, ..egui::Margin::ZERO }));
        let blocks = one.now.graph.is_some();
        let opened = side
            .show_inside(ui, |ui| {
                // Built from blocks: its preview over its settings, the blocks given the middle.
                if blocks {
                    let top = egui::TopBottomPanel::top("material_preview").resizable(true).default_height(PREVIEW).height_range(120.0..=640.0);
                    let top = top.frame(egui::Frame::NONE.inner_margin(egui::Margin { bottom: 4, ..egui::Margin::ZERO }));
                    top.show_inside(ui, |ui| one.draw(ui, world, focused));
                }
                rows(ui, one, &mut open.search, world, root, &mut queue)
            })
            .inner;
        act = opened.map(Act::Open).or(act);
        match blocks {
            true => {
                let compiled = compiled_of(world, root, &one.path, &one.now);
                let OpenMaterial { now, blocks, .. } = one;
                let kind = now.kind;
                if let Some(graph) = now.graph.as_mut() {
                    egui::CentralPanel::default().frame(egui::Frame::NONE).show_inside(ui, |ui| material_blocks::draw(ui, graph, blocks, &compiled, kind, focused));
                }
            }
            false => drop(egui::CentralPanel::default().frame(egui::Frame::NONE).show_inside(ui, |ui| one.draw(ui, world, focused))),
        }
        if one.now != before {
            one.held.get_or_insert(before);
        }
        // Once it's let go of.
        let busy = crate::import_settings::is_dragging_in(ui) || crate::import_settings::is_typing_in(ui) || ui.input(|i| i.pointer.any_down());
        if !busy {
            failed = one.finish(root).err();
        }
        // Written here or changed outside: its picture in Assets is taken again.
        if one.saved != saved {
            written = Some(one.path.clone());
        }
        one.kind = kind_drawn(world, root, &one.path, &one.now);
        one.show(world);
    }
    let path = open.shown().map(|one| one.path.clone()).unwrap_or_default();
    world.resource_mut::<EditorState>().materials = open;
    queue.apply(world);
    if let Some(path) = written {
        Thumbnails::forget(world, &path);
    }
    if let Some(why) = failed {
        world.resource_mut::<EditorState>().toasts.fail(why);
    }
    match act {
        Some(Act::Show(at)) => {
            let_go(world, root);
            world.resource_mut::<EditorState>().materials.shown = at;
        }
        Some(Act::Close(path)) => close(world, root, &path),
        Some(Act::Reveal) => world.resource_mut::<EditorState>().content.reveal(&path),
        Some(Act::Open(parent)) => open_in(world, root, &parent),
        Some(Act::NewInstance) => match crate::content::new_instance_asset(root, &path) {
            Ok(made) => {
                let state = &mut *world.resource_mut::<EditorState>();
                state.content.reveal(&made);
                state.toasts.info(format!("Created {made}, an instance of {}", shown_name(&path, Some(ContentKind::Material))));
                open_in(world, root, &made);
            }
            Err(why) => drop(world.resource_mut::<EditorState>().toasts.fail(why)),
        },
        None => {}
    }
    if let Some(failed) = property_menu::end_frame(ui.ctx()) {
        world.resource_mut::<EditorState>().toasts.fail(failed);
    }
}

/// The open ones, the shown one lit.
fn strip(ui: &mut egui::Ui, open: &OpenMaterials) -> Option<Act> {
    let mut act = None;
    ui.horizontal_wrapped(|ui| {
        for (at, one) in open.open.iter().enumerate() {
            let unsaved = if one.held.is_some() { "*" } else { "" };
            let kind = crate::content::kind_of(&one.path);
            let name = format!("{}  {}{unsaved}", kind.icon(), shown_name(&one.path, Some(kind)));
            let chip = theme::toggle(ui, at == open.shown, name, &one.path);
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

/// What can be done with it, and how its preview is shown: on what, lit how.
fn bar(ui: &mut egui::Ui, one: &mut OpenMaterial, models: &[Preview]) -> Option<Act> {
    let mut act = None;
    theme::panel_bar(ui, |ui| {
        if theme::icon_button(ui, icons::X, "Close").clicked() {
            act = Some(Act::Close(one.path.clone()));
        }
        if theme::icon_button(ui, icons::MAGNIFYING_GLASS, "Show in Assets").clicked() {
            act = Some(Act::Reveal);
        }
        // (A block group has no instances.)
        let group = one.now.kind == MaterialKind::BlockGroup;
        if !group && theme::icon_button(ui, icons::STACK_PLUS, "New Instance: a material based on this one that changes some of its parameters").clicked() {
            act = Some(Act::NewInstance);
        }
        // (An instance is its parent's blocks, or none.)
        if !one.now.is_instance() && one.now.graph.is_none() {
            let hint = "Use Blocks: build it from blocks joined by lines (textures, moving UVs, time, noise, mixing…), starting as it is now";
            if ui.button(format!("{}  Use Blocks", icons::GRAPH)).on_hover_text(hint).clicked() {
                one.now = one.now.with_blocks();
                one.blocks = GraphView::default();
            }
        }
        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
            let mut choices = vec![Preview::Sphere, Preview::Cube, Preview::Plane];
            choices.extend(models.iter().cloned());
            let shown = format!("{}  {}", one.preview.icon(), one.preview.name());
            let popup = ui.id().with("material preview");
            let hint = "What the preview shows it on: a shape, or the model of an object of the level that shows it";
            let button = dropdown_button(ui, popup, &shown, theme::TEXT, 140.0).on_hover_text(hint);
            dropdown_menu(ui, popup, &button, |ui| {
                ui.set_min_width(190.0);
                for (nth, choice) in choices.iter().enumerate() {
                    if nth == 3 {
                        ui.separator();
                        ui.weak("In the level");
                    }
                    if ui.radio(one.preview == *choice, format!("{}  {}", choice.icon(), choice.name())).clicked() {
                        (one.preview, one.framed) = (choice.clone(), false);
                        ui.memory_mut(|m| m.close_popup());
                    }
                }
                if models.is_empty() {
                    ui.separator();
                    ui.weak("No model in the level shows it");
                }
            });
            let methods = [(LightingMethod::PerVertex, "Per-vertex", "Per-vertex lighting"), (LightingMethod::PerPixel, "Per-pixel", "Per-pixel lighting")];
            let name = methods.iter().find(|(method, ..)| *method == one.lighting).map_or("", |(_, name, _)| *name);
            let popup = ui.id().with("material lighting");
            let hint = "How the preview is lit, whatever the level is: per vertex as the PS2 (the default), or per pixel with highlights";
            let button = dropdown_button(ui, popup, &format!("{}  {name}", icons::LIGHTBULB), theme::TEXT, 140.0).on_hover_text(hint);
            dropdown_menu(ui, popup, &button, |ui| {
                ui.set_min_width(160.0);
                ui.weak("LIGHTING METHOD");
                for (method, _, name) in methods {
                    if ui.radio(one.lighting == method, name).clicked() {
                        one.lighting = method;
                        ui.memory_mut(|m| m.close_popup());
                    }
                }
            });
            let whole = shortcuts::with_keys(ui.ctx(), "See all of it", Key::FocusSelected);
            if theme::toggle(ui, false, egui::RichText::new(icons::CORNERS_OUT).size(15.0), &whole).clicked() {
                one.framed = false;
            }
            ui.separator();
            ui.add(egui::Label::new(egui::RichText::new(&one.path).size(11.5).color(theme::TEXT_DIM)).truncate());
        });
    });
    act
}

/// Its settings (an instance's parent and values), what its texture takes and what uses
/// it. Gives an instance's parent to open, if asked.
fn rows(ui: &mut egui::Ui, one: &mut OpenMaterial, search: &mut String, world: &mut World, root: &Path, queue: &mut CommandQueue) -> Option<String> {
    let mut options = world.get_resource_or_init::<DetailsViewOptions>().clone();
    let parent = parent_of(world, root, &one.path, &one.now);
    let drawn = parent.as_ref().map_or_else(|| one.now.clone(), |parent| with_values(&parent.material, &one.now));
    let compiled = compiled_of(world, root, &one.path, &one.now);
    // (Its own blocks with their groups put in; an instance's, its parent's as it's drawn.)
    let cost = if one.now.graph.is_some() && !one.now.is_instance() { compiled.cost } else { drawn.cost() };
    let blocks = drawn.graph.is_some();
    let textures: Vec<(String, Option<TextureFacts>)> = drawn.textures().into_iter().flatten().map(|path| {
        let facts = texture_facts(world, root, &path);
        (path, facts)
    }).collect();
    let content = &mut world.resource_mut::<EditorState>().into_inner().content;
    let mut files = Files::assets(content);
    let in_browser = content.selected().map(str::to_owned);
    // Thumbnails are drawn while the world is only read.
    let mut thumbs = world.remove_resource::<Thumbnails>();
    let pictures = thumbs.as_mut().zip(world.get_resource::<Assets<Image>>());
    files.library = Library::new(in_browser, pictures);
    let mut commands = Commands::new(queue, world);
    let id = one.path.clone();
    let mut open = false;
    let parent_before = one.now.parent.clone();
    // Its colour pickers its own, for this file: closed, keeping their colour, on another.
    let owner = crate::colour_picker::Owner::Asset(egui::Id::new((PANEL, one.path.as_str())));
    crate::colour_picker::owned_by(ui, owner, |ui| {
        ui.push_id(id, |ui| {
            details::settings(ui, PANEL, search, &mut options, &files, &mut |panel: &mut Panel| {
                match one.now.is_instance() {
                    true => open |= details::material_instance_rows(panel, &mut one.now, parent.as_ref(), &mut commands),
                    false => {
                        if let Some(graph) = one.now.graph.as_mut() {
                            details::material_block_rows(panel, graph, one.blocks.selected, &compiled, &mut commands);
                        }
                        details::material_file_rows(panel, &mut one.now, &mut commands);
                        // (A group's blocks are never parameters: its Group Inputs are what changes.)
                        if one.now.kind != MaterialKind::BlockGroup {
                            details::material_parameter_rows(panel, &mut one.now);
                        }
                        details::material_physics_rows(panel, &mut one.now, &mut commands);
                    }
                }
                about(panel, &textures, &drawn);
                cost_rows(panel, &cost, blocks);
                used_by(panel, one);
                false
            })
        });
    });
    drop(files);
    if let Some(thumbs) = thumbs {
        world.insert_resource(thumbs);
    }
    world.get_resource_or_init::<DetailsViewOptions>().set_if_neq(options);
    // A parent that would come round to it again is refused, as Unreal does.
    if one.now.parent != parent_before {
        if let Some(ParentTrouble::Loop(round)) = parent_of(world, root, &one.path, &one.now).and_then(|parent| parent.trouble) {
            one.now.parent = parent_before.clone();
            world.resource_mut::<EditorState>().toasts.fail(format!("Its parent can't be one of its own instances: {}", round.join(" → ")));
        }
    }
    open.then_some(parent_before).flatten()
}

/// An instance as its parent `parent` (as that's drawn) and its values make it.
fn with_values(parent: &MaterialAsset, instance: &MaterialAsset) -> MaterialAsset {
    let mut drawn = parent.clone();
    for (name, value) in &instance.values {
        drawn.set_value(name, value);
    }
    drawn
}

/// Its texture's size and what it takes on the graphics card, with a copy for Up Close.
struct TextureMemory {
    size: UVec2,
    bytes: u64,
    mipmaps: u32,
}

/// What its texture is as the tab shows it.
enum TextureFacts {
    Reading,
    /// Not in assets/, or it can't be read: the material shows its colour alone.
    Missing,
    There(TextureMemory),
}

/// What the texture at `path` is, in the `assets/` at `root`.
fn texture_facts(world: &World, root: &Path, path: &str) -> Option<TextureFacts> {
    // (One of a model's file, `chair.glb#Texture0`, is there with its file.)
    if !root.join(path.split('#').next().unwrap_or_default()).is_file() {
        return Some(TextureFacts::Missing);
    }
    let server = world.get_resource::<AssetServer>()?;
    let handle = server.get_handle::<Image>(path);
    if handle.as_ref().is_some_and(|handle| matches!(server.get_load_state(handle), Some(LoadState::Failed(_)))) {
        return Some(TextureFacts::Missing);
    }
    let Some(image) = handle.and_then(|handle| world.get_resource::<Assets<Image>>()?.get(&handle)) else { return Some(TextureFacts::Reading) };
    let descriptor = &image.texture_descriptor;
    let bytes = image.data.as_ref().map_or_else(
        || {
            let pixels = u64::from(descriptor.size.width) * u64::from(descriptor.size.height) * 4;
            if descriptor.mip_level_count > 1 { pixels * 4 / 3 } else { pixels }
        },
        |data| data.len() as u64,
    );
    Some(TextureFacts::There(TextureMemory { size: image.size(), bytes, mipmaps: descriptor.mip_level_count.saturating_sub(1) }))
}

/// Its textures' memory (Unreal: a material's Stats, its textures' Resource Size): its own,
/// or its blocks'.
fn about(panel: &mut Panel, textures: &[(String, Option<TextureFacts>)], material: &MaterialAsset) {
    panel.section("Texture Memory", "memory texture size bytes mipmaps graphics card", |ui, _| {
        let line = |ui: &mut egui::Ui, name: &str, value: String, hint: &str| {
            ui.label(name).on_hover_text(hint);
            ui.add(egui::Label::new(egui::RichText::new(&value).color(theme::TEXT_DIM)).truncate()).on_hover_text(value);
            ui.end_row();
        };
        details::grid(ui, "material memory", |ui| {
            if textures.is_empty() {
                line(ui, "Texture", "None: its colour alone takes nothing".into(), "It has no texture");
            }
            for (nth, (path, texture)) in textures.iter().enumerate() {
                match texture {
                    None | Some(TextureFacts::Reading) => line(ui, "Texture", format!("{} (reading…)", file_name(path)), "Its texture, still being read"),
                    Some(TextureFacts::Missing) => {
                        let hint = "It isn't in assets/, or it can't be read: the material shows its colour alone (white from blocks) until it's there";
                        line(ui, "Texture", format!("{} (missing)", file_name(path)), hint);
                    }
                    Some(TextureFacts::There(facts)) => {
                        line(ui, "Texture", file_name(path).to_owned(), path);
                        line(ui, "Size", format!("{} × {}", facts.size.x, facts.size.y), "Its size in the game, after its import settings");
                        line(ui, "Mipmaps", facts.mipmaps.to_string(), "Its smaller copies, for far away");
                        // (Only its first is copied for Up Close.)
                        let copy = nth == 0 && material.filter != nos_engine::material::MaterialFilter::Texture;
                        let total = if copy { facts.bytes * 2 } else { facts.bytes };
                        let hint = if copy { "On the graphics card: the texture, and the copy Up Close keeps for this material" } else { "On the graphics card, its mipmaps too; shared with all that use the texture" };
                        line(ui, "Memory", bytes(total), hint);
                    }
                }
            }
        });
    });
}

/// What it costs to draw at each pixel it covers (Unreal: the Material Editor's Stats):
/// textures read, and for one of `blocks` those it works out and their values.
fn cost_rows(panel: &mut Panel, cost: &MaterialCost, blocks: bool) {
    panel.section("Cost", "cost stats texture reads samples blocks values instructions quality", |ui, _| {
        let line = |ui: &mut egui::Ui, name: &str, value: String, hint: &str| {
            ui.label(name).on_hover_text(hint);
            ui.label(egui::RichText::new(value).color(theme::TEXT_DIM)).on_hover_text(hint);
            ui.end_row();
        };
        details::grid(ui, "material cost", |ui| {
            let most = if blocks { format!(" of {}", graph::MOST_TEXTURES) } else { String::new() };
            line(ui, "Texture Reads", format!("{}{most}", cost.texture_reads), "Textures read at each pixel it covers: the more, the costlier");
            if !blocks {
                return;
            }
            line(ui, "Blocks", cost.blocks.to_string(), "Blocks worked out at each pixel: those that reach its Output, a group's counted as the blocks in it");
            line(ui, "Values", format!("{} of {}", cost.values, graph::MOST_VALUES), "Numbers, colours, UVs, frames and noises given to its shader as it's drawn");
            if cost.code_blocks > 0 {
                line(ui, "Code Blocks", cost.code_blocks.to_string(), "Code blocks cost what their own code does");
            }
            if cost.by_quality > 0 {
                let hint = "By Quality blocks: at a lower Material Quality (the player's, or Project Settings > Rendering's in the editor), what only a better one needs is left out";
                line(ui, "By Quality", cost.by_quality.to_string(), hint);
            }
        });
    });
}

/// What used it as it was opened: levels, prefabs, the open level.
fn used_by(panel: &mut Panel, one: &OpenMaterial) {
    panel.section("Used By", "used referenced levels objects prefabs", |ui, _| {
        if one.used_by.is_empty() {
            ui.weak("Nothing uses it");
        }
        for (name, about) in &one.used_by {
            ui.add(egui::Label::new(name).truncate()).on_hover_text(about);
        }
    });
}

// ---------------------------------------------------------------------------
// The preview
// ---------------------------------------------------------------------------

impl OpenMaterial {
    /// Draws its preview where `ui` has room, and takes the mouse there.
    fn draw(&mut self, ui: &mut egui::Ui, world: &mut World, focused: bool) {
        let (rect, picture) = ui.allocate_exact_size(ui.available_size(), egui::Sense::click_and_drag());
        let Some(mut look) = world.get::<ModelLook>(self.look).cloned() else { return };
        ui.painter().rect_filled(rect, 0.0, theme::BG_THUMB);
        let pixels = (rect.size() * ui.ctx().pixels_per_point()).round();
        look.size = UVec2::new(pixels.x.max(1.0) as u32, pixels.y.max(1.0) as u32).min(UVec2::splat(8192));
        let at = world.get::<LookedAt>(self.look);
        let centre = |text: &str| {
            ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, text, egui::FontId::proportional(13.0), theme::TEXT_DIM);
        };
        match (&self.picture, at.is_some_and(|at| at.failed)) {
            (_, true) => centre("Its model can't be read"),
            (Some((_, texture)), _) => drop(ui.painter().image(*texture, rect, egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)), egui::Color32::WHITE)),
            (None, _) => centre("Reading…"),
        }
        if let (false, Some(facts)) = (self.framed, at.and_then(|at| at.facts.clone())) {
            look.frame(facts.low, facts.high);
            self.framed = true;
        }
        self.mouse(ui, &picture, &mut look);
        if focused && !ui.ctx().wants_keyboard_input() && shortcuts::keymap(ui.ctx()).consume(Key::FocusSelected, ui.ctx()) {
            self.framed = false;
        }
        if let Some(mut at) = world.get_mut::<ModelLook>(self.look) {
            at.set_if_neq(look);
        }
    }

    /// Left or right drags turn the camera around it, the middle button moves it, the
    /// wheel zooms (as the Model tab's).
    fn mouse(&mut self, ui: &egui::Ui, picture: &egui::Response, look: &mut ModelLook) {
        use egui::PointerButton::{Middle, Primary, Secondary};
        let rect = picture.rect;
        let pointer = ui.input(|i| i.pointer.clone());
        let over = pointer.hover_pos().filter(|at| rect.contains(*at) && ui.ctx().layer_id_at(*at) == Some(ui.layer_id()));
        if over.is_some() {
            look.zoom(ui.input(|i| i.smooth_scroll_delta.y) / 50.0);
        }
        if ui.ctx().dragged_id().is_some_and(|id| id != picture.id) {
            self.drag = None;
            return;
        }
        if over.is_some() && pointer.any_pressed() {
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
        if ![Primary, Secondary, Middle].into_iter().any(|button| pointer.button_down(button)) {
            self.drag = None;
        }
    }
}

#[cfg(test)]
#[path = "material_tab_tests.rs"]
mod tests;
