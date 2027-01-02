//! Content Browser: the folders and files in `assets/`.
//!
//! Assets can live in any folder. Objects refer to them by path, so moving or
//! renaming here also corrects the saved levels, the open one and undo steps.
//! (Doing it in Windows Explorer doesn't.) Deleting first shows what uses it, as
//! Unreal's Delete Assets window (ours: Delete from Assets, with Delete Anyway
//! for its Force Delete and Replace and Delete for its Replace References).
//!
//! An asset's import settings are in a file beside it (`sofa.glb.import.ron`,
//! `nos_engine::import`), which isn't shown as one of its own: what's done here with the
//! asset is done with it too.
//!
//! Below the assets, **C++ Classes** (Unreal's C++ Classes folder) lists the
//! game's C++ classes (`cpp_classes`): dragged into the level, one is placed
//! as an Empty with the class.

use std::{
    collections::{BTreeMap, HashSet},
    path::{Path, PathBuf},
};

use bevy::prelude::*;
use bevy_egui::egui;
use nos_engine::{
    actor::{DataAsset, DataTable, DataText, DATA_EXTENSION, TABLE_EXTENSION},
    curve::{CurveKind, CURVE_EXTENSION},
    anim::{
        sequence::{Sequence, SEQUENCE_EXTENSION},
        states::{AnimationStates, STATES_EXTENSION},
    },
    import::{asset_of_settings, settings_file, ImportSettings},
    lightmap::{level_of_lightmap_file, lightmap_file},
    level::{apply_object, object_data, write_safely},
    material::{graph::MaterialGraph, Found, MaterialAsset, MaterialKind, BLOCK_GROUP_EXTENSION, MATERIAL_EXTENSION},
    nav::{level_of_navigation_file, navigation_file},
    particles::PARTICLE_SYSTEM_EXTENSION,
    physics::material::PHYSICS_MATERIAL_EXTENSION,
    prelude::*,
    sound::is_sound_file,
};

use crate::{
    camera::EditorCamera,
    cpp_classes::{class_in, class_path, CppClassList, CLASSES_FOLDER, CLASSES_NAME},
    history::EditorHistory,
    outliner::add_objects,
    references::{self, is_in, NotPaths, Referencer},
    sound_ui::listen_to_file,
    theme::{self, icons, Row},
    thumbs::{Picture, Thumbnails},
    toast::ToastKind,
    ui::{assets_root, EditorHidden, EditorState, Leave, Leaving},
};

/// The endings of videos.
pub const VIDEO_EXTENSIONS: [&str; 7] = ["mp4", "mkv", "webm", "mov", "avi", "mpg", "mpeg"];

/// The engine looks for these files in a fixed place.
const FIXED: [&str; 1] = ["levels"];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ContentKind {
    Level,
    Prefab,
    Model,
    Sound,
    Video,
    Sequence,
    Image,
    /// A screen effect's shader (`.wgsl`), for a camera's Post Process
    /// Materials. Unreal: a post-process material.
    Shader,
    /// A data asset (`.data.ron`) of one of the game's kinds of data. Unreal: a
    /// data asset.
    Data,
    /// A model's animation states (`.states.ron`). Unreal: an Animation Blueprint.
    AnimationStates,
    /// How a surface looks (`.material.ron`), shown by many objects; or a screen effect's or a
    /// widget's (its kind). Unreal: a Material.
    Material,
    /// Blocks that materials' Group blocks use (`.blocks.ron`). Unreal: a Material Function.
    BlockGroup,
    /// Emitters played together (`.particles.ron`), by a Particles object or game code.
    /// Unreal: a Niagara System.
    ParticleSystem,
    /// Named rows of one of the game's kinds of data (`.table.ron`), read by game code.
    /// Unreal: a Data Table.
    DataTable,
    /// Keys of a number, vector or colour over time (`.curve.ron`), read by game code.
    /// Unreal: a Curve (Float, Vector, Linear Color).
    Curve,
    /// What a surface is to physics (`.physmat.ron`): its friction, bounciness and surface
    /// type, chosen on a material or an object's collision. Unreal: a Physical Material.
    PhysicsMaterial,
    /// One of the game's C++ classes, in C++ Classes (not a file of `assets/`).
    CppClass,
    Other,
}

impl ContentKind {
    pub fn icon(self) -> &'static str {
        match self {
            Self::Level => icons::MAP_TRIFOLD,
            Self::Prefab => icons::PACKAGE,
            Self::Model => icons::CUBE,
            Self::Sound => icons::SPEAKER_HIGH,
            Self::Video => icons::TELEVISION,
            Self::Sequence => icons::FILM_STRIP,
            Self::Image => icons::IMAGE,
            Self::Shader => icons::CIRCLE_HALF,
            Self::Data => icons::IDENTIFICATION_CARD,
            Self::AnimationStates => icons::PERSON_SIMPLE_WALK,
            Self::Material => icons::PALETTE,
            Self::BlockGroup => icons::GRAPH,
            Self::ParticleSystem => icons::SPARKLE,
            Self::DataTable => icons::TABLE,
            Self::Curve => icons::BEZIER_CURVE,
            Self::PhysicsMaterial => icons::BASKETBALL,
            Self::CppClass => icons::CODE,
            Self::Other => icons::FILE,
        }
    }

    pub fn color(self) -> egui::Color32 {
        match self {
            Self::Level | Self::Sequence => theme::kind::LEVEL,
            Self::Prefab => theme::kind::PREFAB,
            Self::Model | Self::Video | Self::AnimationStates => theme::kind::MODEL,
            Self::Sound => theme::kind::SOUND,
            Self::Image | Self::Material | Self::BlockGroup => theme::kind::IMAGE,
            Self::ParticleSystem => theme::kind::EFFECT,
            Self::Shader => theme::kind::SHADER,
            Self::Data | Self::DataTable | Self::Curve => theme::kind::DATA,
            Self::PhysicsMaterial => theme::kind::SHAPE,
            Self::CppClass => theme::kind::EVENT,
            Self::Other => theme::TEXT_DIM,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Image => "Texture",
            Self::Level => "Level",
            Self::Prefab => "Prefab",
            Self::Model => "Model",
            Self::Sound => "Sound",
            Self::Video => "Video",
            Self::Sequence => "Sequence",
            Self::Shader => "Shader",
            Self::Data => "Data File",
            Self::AnimationStates => "Animation States",
            Self::Material => "Material",
            Self::BlockGroup => "Block Group",
            Self::ParticleSystem => "Particle System",
            Self::DataTable => "Data Table",
            Self::Curve => "Curve",
            Self::PhysicsMaterial => "Physics Material",
            Self::CppClass => "C++ Class",
            Self::Other => "File",
        }
    }

    pub fn can_place(self) -> bool {
        matches!(self, Self::Prefab | Self::Model | Self::Sound | Self::Video | Self::CppClass)
    }
}

#[derive(Clone, Debug)]
pub struct ContentEntry {
    /// Path relative to `assets/`, forward slashes.
    pub path: String,
    pub kind: ContentKind,
    /// For [`ContentKind::Data`]: the kind of data it says it is; "" for a file
    /// that can't be read. For [`ContentKind::DataTable`], the kind of its rows.
    pub data_kind: String,
}

/// A data table as Assets last found it, for the fields that choose one of its rows
/// (`RowRef`): its path, the kind of its rows and their names, in order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TableInfo {
    pub path: String,
    pub kind: String,
    pub rows: Vec<String>,
}

pub struct Content {
    files: Vec<ContentEntry>,
    /// Like the files' paths; `assets/` itself is "".
    folders: Vec<String>,
    scanned: bool,
    /// The folder on show.
    folder: String,
    search: String,
    /// Show only this kind, from all folders inside the one on show.
    only: Option<ContentKind>,
    /// Width of a picture.
    tile: f32,
    /// File or folder that was clicked last.
    selected: Option<String>,
    scroll_to_selected: bool,
    /// Folders that are folded out in the tree.
    open: HashSet<String>,
    /// The name being typed for a new folder (`None`) or an existing path.
    naming: Option<(Option<String>, String)>,
    /// The Delete from Assets window, when it's open.
    deleting: Option<Deleting>,
    /// [`Content::reveal`] asked for the Content Browser to be shown.
    wants_showing: bool,
    /// It was clicked last, so it has the keys (Delete), as a panel in Unreal.
    focused: bool,
    /// A file or folder whose right-click menu is shown without a right-click
    /// (screenshots).
    menu_open: Option<String>,
    /// The game's C++ classes, for C++ Classes.
    pub classes: CppClassList,
    /// C++ Classes is shown: the game has C++ or classes of it.
    show_classes: bool,
    /// The kinds of data the game has, for New > Data File.
    pub data_kinds: Vec<String>,
    /// What's typed in that menu's search box.
    kind_search: String,
    /// The data assets with unsaved changes (`data_assets`): marked with a `*`.
    unsaved: Vec<String>,
    /// The names of each data table's rows, by its path, as saved.
    table_rows: BTreeMap<String, Vec<String>>,
}

/// The Delete from Assets window: what's to go and what uses it.
pub struct Deleting {
    /// The file or folder chosen.
    path: String,
    /// The files that go: that one, or all in the folder.
    files: Vec<String>,
    users: Vec<Referencer>,
    /// What to put in its place (Replace and Delete), once chosen.
    replacement: Option<String>,
}

impl Default for Content {
    fn default() -> Self {
        Self {
            files: Vec::new(),
            folders: Vec::new(),
            scanned: false,
            folder: String::new(),
            search: String::new(),
            only: None,
            tile: 96.0,
            selected: None,
            scroll_to_selected: false,
            open: HashSet::from([String::new()]),
            naming: None,
            deleting: None,
            wants_showing: false,
            focused: false,
            menu_open: None,
            classes: CppClassList::default(),
            show_classes: false,
            data_kinds: Vec::new(),
            kind_search: String::new(),
            unsaved: Vec::new(),
            table_rows: BTreeMap::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Action {
    Show(String),
    /// Ask for the name of a new folder in this one.
    AskFolder(String),
    NewFolder(String),
    /// Open the Delete from Assets window for a file or folder.
    Delete(String),
    /// Delete it, putting `replace_with` where it's used, or leaving what
    /// uses it without it (Delete Anyway).
    ConfirmDelete { path: String, replace_with: Option<String> },
    /// Copy a file beside it, then rename the copy.
    Duplicate(String),
    Move { from: String, to: String },
    Place(String),
    PlaceAnimated(String),
    Listen(String),
    OpenLevel(String),
    OpenSequence(String),
    /// Open Windows Explorer there, with the file chosen.
    ShowInExplorer(String),
    /// Put the file's whole path on the disk in the clipboard.
    CopyFilePath(String),
    /// Open these files of a C++ class in the code editor.
    OpenCode(Vec<PathBuf>),
    /// Tools > New C++ Class's window.
    NewCppClass,
    /// Windows Explorer at a file that isn't an asset (a class's header).
    ShowOnDisk(PathBuf),
    /// Put this text in the clipboard.
    CopyText(String),
    /// Make a data asset of this kind in this folder, its name typed next.
    NewData { folder: String, kind: String },
    /// Make an Animation States file in this folder, its name typed next.
    NewStates(String),
    /// Make a sequence in this folder, its name typed next.
    NewSequence(String),
    /// Make a material in this folder, its name typed next.
    NewMaterial(String),
    /// Makes a new block group in this folder.
    NewBlockGroup(String),
    /// Make a particle system in this folder, its name typed next.
    NewParticleSystem(String),
    /// Make a curve of this kind in this folder, its name typed next.
    NewCurve { folder: String, kind: CurveKind },
    /// Make a physics material in this folder, its name typed next.
    NewPhysicsMaterial(String),
    /// Make an instance of this material beside it, its name typed next.
    NewInstance(String),
    /// Open a data file, a model, a texture or a sound in its tab ([`open_asset`]).
    Open(String),
    /// Choose files to copy into this folder (`import`).
    Import(String),
    /// Read an asset's file again, from where it was imported if it's still there.
    Reimport(String),
    /// Show an asset's import settings in their tab (`import_settings`).
    ImportSettings(String),
}

// ---------------------------------------------------------------------------
// Files
// ---------------------------------------------------------------------------

pub fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

pub fn parent(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(parent, _)| parent)
}

pub fn join(folder: &str, name: &str) -> String {
    if folder.is_empty() {
        name.to_owned()
    } else {
        format!("{folder}/{name}")
    }
}

/// The engine looks for it in a fixed place, or it isn't a file of `assets/`
/// (C++ Classes): it can't be moved, renamed or have folders made in it.
pub(crate) fn is_fixed(path: &str) -> bool {
    let top = path.split('/').next().unwrap_or("");
    FIXED.contains(&top) || top == CLASSES_FOLDER
}

/// Whether `path` is a level's file.
fn is_level(path: &str) -> bool {
    kind_of(file_name(path)) == ContentKind::Level
}

/// The files the engine keeps beside a level, built from it (Unreal: its built
/// data): its lightmaps and its navigation mesh, with what each is called in a
/// message. They go with it, are copied and deleted with it, and listed as its.
fn built_data(level: &Path) -> [(PathBuf, &'static str); 2] {
    [(lightmap_file(level), "lightmaps"), (navigation_file(level), "navigation mesh")]
}

/// The name of the level a file named `name` is the built data of ([`built_data`]).
fn level_of_built_data(name: &str) -> Option<String> {
    level_of_lightmap_file(name).or_else(|| level_of_navigation_file(name))
}

pub fn kind_of(name: &str) -> ContentKind {
    let name = name.to_ascii_lowercase();
    if name.ends_with(&format!(".{LEVEL_EXTENSION}")) {
        return ContentKind::Level;
    }
    if name.ends_with(&format!(".{PREFAB_EXTENSION}")) {
        return ContentKind::Prefab;
    }
    if name.ends_with(&format!(".{DATA_EXTENSION}")) {
        return ContentKind::Data;
    }
    if name.ends_with(&format!(".{STATES_EXTENSION}")) {
        return ContentKind::AnimationStates;
    }
    if name.ends_with(&format!(".{SEQUENCE_EXTENSION}")) {
        return ContentKind::Sequence;
    }
    if name.ends_with(&format!(".{MATERIAL_EXTENSION}")) {
        return ContentKind::Material;
    }
    if name.ends_with(&format!(".{BLOCK_GROUP_EXTENSION}")) {
        return ContentKind::BlockGroup;
    }
    if name.ends_with(&format!(".{PARTICLE_SYSTEM_EXTENSION}")) {
        return ContentKind::ParticleSystem;
    }
    if name.ends_with(&format!(".{TABLE_EXTENSION}")) {
        return ContentKind::DataTable;
    }
    if name.ends_with(&format!(".{CURVE_EXTENSION}")) {
        return ContentKind::Curve;
    }
    if name.ends_with(&format!(".{PHYSICS_MATERIAL_EXTENSION}")) {
        return ContentKind::PhysicsMaterial;
    }
    if asset_of_settings(&name).is_some() {
        return ContentKind::Other; // import settings whose asset is gone
    }
    match name.rsplit('.').next().unwrap_or("") {
        "glb" | "gltf" => ContentKind::Model,
        _ if is_sound_file(&name) => ContentKind::Sound,
        ending if VIDEO_EXTENSIONS.contains(&ending) => ContentKind::Video,
        "ron" => ContentKind::Sequence,
        "png" | "jpg" | "jpeg" | "tga" | "bmp" | "ktx2" => ContentKind::Image,
        "wgsl" => ContentKind::Shader,
        _ => ContentKind::Other,
    }
}

/// The first sound file in a folder.
pub fn sounds_in(root: &Path, folder: &str) -> Option<String> {
    let files = std::fs::read_dir(root.join(folder)).ok()?.flatten();
    files.map(|f| join(folder, &f.file_name().to_string_lossy())).filter(|f| is_sound_file(f)).min()
}

impl Content {
    pub fn show(&mut self, folder: &str) {
        self.folder = folder.to_owned();
        self.search.clear();
        self.only = None;
        self.selected = None;
        let mut around = folder;
        while !around.is_empty() {
            around = parent(around);
            self.open.insert(around.to_owned());
        }
    }

    /// Shows a file that was just made, and the Content Browser with it.
    pub fn reveal(&mut self, path: &str) {
        self.wants_showing = true;
        self.show(parent(path));
        self.selected = Some(path.to_owned());
        self.scroll_to_selected = true;
        self.scanned = false;
    }

    /// Chooses the asset `path`, in its folder, if it isn't chosen already.
    pub fn select(&mut self, path: &str) {
        if self.selected.as_deref() != Some(path) {
            self.show(parent(path));
            self.selected = Some(path.to_owned());
            self.scroll_to_selected = true;
        }
    }

    /// The folder on show.
    pub fn open_folder(&self) -> &str {
        &self.folder
    }

    /// The assets that are `path`, or in the folder `path`.
    fn files_in(&self, path: &str) -> Vec<String> {
        self.files.iter().filter(|f| is_in(&f.path, path)).map(|f| f.path.clone()).collect()
    }

    /// The file or folder chosen in it last, as Unreal's selected asset (Details'
    /// "Use Selected Asset from Content Browser").
    pub fn selected(&self) -> Option<&str> {
        self.selected.as_deref()
    }

    /// A window of its own is open (Rename, New folder, Delete from Assets).
    pub fn has_window(&self) -> bool {
        self.naming.is_some() || self.deleting.is_some()
    }

    /// Its files are looked for again when it's drawn next.
    pub fn look_again(&mut self) {
        self.scanned = false;
    }

    /// Something asked to be shown (a file just made): the editor shows the
    /// Content Browser (the drawer, or its tab), as Unreal syncs it to a new asset.
    pub fn take_show_request(&mut self) -> bool {
        std::mem::take(&mut self.wants_showing)
    }

    /// It was clicked last, so its keys (Delete) aren't the level's.
    pub fn has_keys(&self) -> bool {
        self.focused
    }

    /// Shows the right-click menu of a file or folder in the folder on show,
    /// as if it had been right-clicked (`--asset-menu`, for screenshots).
    pub fn open_menu(&mut self, path: &str) {
        self.selected = Some(path.to_owned());
        self.menu_open = Some(path.to_owned());
    }

    /// Something else was clicked, or it was hidden.
    pub fn lose_keys(&mut self) {
        self.focused = false;
    }

    pub fn folder_for_new_files(&self) -> String {
        if self.folder.is_empty() || is_fixed(&self.folder) {
            "Prefabs".into()
        } else {
            self.folder.clone()
        }
    }

    pub fn files_of(&mut self, kind: ContentKind) -> Vec<String> {
        if !self.scanned {
            self.scan(&assets_root());
        }
        self.files.iter().filter(|f| f.kind == kind).map(|f| f.path.clone()).collect()
    }

    /// The material files of `kinds`, as they were when last looked through (an instance
    /// is of its parent's kind: [`material_kind`]).
    pub fn materials_of(&mut self, kinds: &[MaterialKind]) -> Vec<String> {
        if !self.scanned {
            self.scan(&assets_root());
        }
        let fits = |f: &&ContentEntry| f.kind == ContentKind::Material && kinds.iter().any(|kind| kind.name() == f.data_kind || (f.data_kind.is_empty() && *kind == MaterialKind::Surface));
        self.files.iter().filter(fits).map(|f| f.path.clone()).collect()
    }

    /// The data tables, each with the kind of its rows and their names ("" and none
    /// for one that can't be read).
    pub fn data_tables(&mut self) -> Vec<TableInfo> {
        if !self.scanned {
            self.scan(&assets_root());
        }
        let tables = self.files.iter().filter(|f| f.kind == ContentKind::DataTable);
        let rows = |path: &str| self.table_rows.get(path).cloned().unwrap_or_default();
        tables.map(|f| TableInfo { path: f.path.clone(), kind: f.data_kind.clone(), rows: rows(&f.path) }).collect()
    }

    /// The data assets, each with its kind of data.
    pub fn data_assets(&mut self) -> Vec<(String, String)> {
        if !self.scanned {
            self.scan(&assets_root());
        }
        let data = self.files.iter().filter(|f| f.kind == ContentKind::Data);
        data.map(|f| (f.path.clone(), f.data_kind.clone())).collect()
    }

    /// What the file or folder at `path` is, in words ([`DraggedAsset::what`]).
    fn what_is(&self, path: &str, kind: Option<ContentKind>) -> String {
        let data_kind = || self.files.iter().find(|f| f.path == path).map_or("", |f| f.data_kind.as_str());
        match kind {
            None => "Folder".into(),
            Some(ContentKind::Data) => match data_kind() {
                "" => "Data File that can't be read".into(),
                kind => kind.into(),
            },
            Some(kind) => kind.label().into(),
        }
    }

    /// Sound files, and folders with some in them, for choosing one.
    pub fn sounds(&mut self) -> Vec<String> {
        if !self.scanned {
            self.scan(&assets_root());
        }
        let files = self.files.iter().filter(|f| f.kind == ContentKind::Sound);
        let mut sounds: Vec<String> = files.map(|f| f.path.clone()).collect();
        let mut folders: Vec<String> = sounds.iter().map(|f| parent(f).to_owned()).collect();
        folders.dedup();
        sounds.extend(folders);
        sounds.sort_by_key(|path| path.to_lowercase());
        sounds
    }

    pub(crate) fn scan(&mut self, root: &Path) {
        fn walk(dir: &Path, at: &str, content: &mut Content) {
            let Ok(entries) = std::fs::read_dir(dir) else { return };
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                let path = join(at, &name);
                if name.starts_with('.') {
                    continue;
                }
                if entry.path().is_dir() {
                    content.folders.push(path.clone());
                    walk(&entry.path(), &path, content);
                } else if asset_of_settings(&name).is_some_and(|asset| dir.join(asset).is_file()) {
                    // An asset's import settings: the asset's, not one of their own. (One
                    // whose asset was taken away elsewhere shows, to be deleted.)
                } else if level_of_built_data(&name).is_some_and(|level| dir.join(level).is_file()) {
                    // A level's lightmaps or navigation mesh: the level's, as its import
                    // settings are an asset's.
                } else {
                    let kind = kind_of(&name);
                    let data_kind = match kind {
                        ContentKind::Data => DataAsset::load(&entry.path()).map(|data| data.kind).unwrap_or_default(),
                        ContentKind::DataTable => match DataTable::load(&entry.path()) {
                            Ok(table) => {
                                content.table_rows.insert(path.clone(), table.rows.into_iter().map(|row| row.name).collect());
                                table.kind
                            }
                            Err(_) => String::new(),
                        },
                        // Its kind (a surface's, a screen effect's or a widget's): once all are found.
                        _ => String::new(),
                    };
                    content.files.push(ContentEntry { kind, path, data_kind });
                }
            }
        }
        self.files.clear();
        self.folders.clear();
        self.table_rows.clear();
        walk(root, "", self);
        for file in self.files.iter_mut().filter(|f| f.kind == ContentKind::Material) {
            file.data_kind = material_kind(root, &file.path).map(|kind| kind.name().to_owned()).unwrap_or_default();
        }
        self.files.sort_by_key(|f| f.path.to_lowercase());
        self.folders.sort_by_key(|f| f.to_lowercase());
        self.scanned = true;
        // Show the nearest folder that still exists (C++ Classes always does).
        while !self.folder.is_empty() && self.folder != CLASSES_FOLDER && !self.folders.contains(&self.folder) {
            self.folder = parent(&self.folder).to_owned();
        }
    }
}

/// The kind of the material file `path` of `root`: an instance's is its parent's (and so on
/// up, as the engine draws it); none if it can't be read.
pub(crate) fn material_kind(root: &Path, path: &str) -> Option<MaterialKind> {
    let material = MaterialAsset::load(&root.join(path)).ok()?;
    if !material.is_instance() {
        return Some(material.kind);
    }
    let find = |at: &str| MaterialAsset::load(&root.join(at)).map_or(Found::Missing, Found::Read);
    material.resolve(path, find).map(|resolved| resolved.material.kind)
}

/// What `path` is called after `from` became `to`, if that affects it: `from` itself,
/// something in it (`from/...`), or something of its file (`from#Texture0`, a texture
/// packed in a model).
pub fn after_move(path: &str, from: &str, to: &str) -> Option<String> {
    let rest = path.strip_prefix(from)?;
    (rest.is_empty() || rest.starts_with('/') || rest.starts_with('#')).then(|| format!("{to}{rest}"))
}

pub(crate) fn check_name(name: &str) -> Result<(), String> {
    let allowed = |c: char| c.is_alphanumeric() || matches!(c, ' ' | '_' | '-' | '.' | '(' | ')');
    if name.is_empty() || name.trim() != name || name.starts_with('.') || name.ends_with('.') {
        return Err(format!("\"{name}\" can't be used as a name"));
    }
    match name.chars().find(|c| !allowed(*c)) {
        Some(c) => Err(format!("A name can't contain {c}")),
        None => Ok(()),
    }
}

fn create_folder(root: &Path, path: &str) -> Result<(), String> {
    check_name(file_name(path))?;
    if is_fixed(path) {
        return Err("Levels don't have folders".into());
    }
    std::fs::create_dir(root.join(path)).map_err(|e| format!("Can't create {path}: {e}"))?;
    // Git doesn't keep empty folders.
    let _ = std::fs::write(root.join(path).join(".gitkeep"), "");
    Ok(())
}

/// Deletes a file, or a folder with all in it. With `replace_with`, what used
/// it uses that instead (Unreal's Replace References); otherwise what used it
/// is left without it (Delete Anyway). Ask first with [`references::referencers`].
/// Returns how many files were corrected.
fn delete_on_disk(root: &Path, path: &str, replace_with: Option<&str>, not: &NotPaths) -> Result<usize, String> {
    if path.is_empty() || FIXED.contains(&path) {
        return Err(format!("The engine needs {}", shown_name(path, None)));
    }
    let target = root.join(path);
    if !target.exists() {
        return Err(format!("{path} isn't there any more"));
    }
    let corrected = match replace_with {
        Some(_) if target.is_dir() => return Err("Replace and Delete works on one asset".into()),
        Some(to) if !root.join(to).is_file() || to == path => return Err(format!("{to} isn't there")),
        Some(to) => references::retarget_on_disk(root, path, to, not)?,
        None => Vec::new(),
    };
    // Correct first: if that fails, nothing is lost.
    for (file, text) in &corrected {
        write_safely(file, text).map_err(|e| format!("Nothing deleted, can't correct {e}"))?;
    }
    if target.is_dir() {
        std::fs::remove_dir_all(&target)
    } else {
        std::fs::remove_file(&target)
    }
    .map_err(|e| format!("Can't delete {path}: {e}"))?;
    // (Gone already with its folder.)
    let settings = settings_file(&target);
    if settings.is_file() {
        std::fs::remove_file(&settings).map_err(|e| format!("Deleted {path}, but not its import settings: {e}"))?;
    }
    // A level's lightmaps and navigation mesh go with it (Unreal: its built data).
    for (file, what) in built_data(&target) {
        if is_level(path) && file.is_file() {
            std::fs::remove_file(&file).map_err(|e| format!("Deleted {path}, but not its {what}: {e}"))?;
        }
    }
    Ok(corrected.len())
}

/// What [`move_asset`] did with the files that named what moved.
#[derive(Debug, Default, PartialEq)]
struct Corrected {
    /// How many name the new place now.
    files: usize,
    /// Those that couldn't be written, as paths in `assets/`: as they were,
    /// naming the old place.
    failed: Vec<String>,
}

/// Moves or renames a file or folder and corrects the levels, prefabs and data
/// assets that use it. An error means nothing moved.
fn move_asset(root: &Path, from: &str, to: &str, not: &NotPaths) -> Result<Corrected, String> {
    check_name(file_name(to))?;
    if is_fixed(from) || is_fixed(to) {
        return Err("Levels have to stay in their own folder".into());
    }
    if after_move(to, from, "").is_some() {
        return Err(format!("{from} can't go inside itself"));
    }
    let (source, target) = (root.join(from), root.join(to));
    if target.exists() {
        return Err(format!("{to} already exists"));
    }
    // Its import settings go along. Left behind by another, they'd become this one's.
    let (its_settings, new_settings) = (settings_file(&source), settings_file(&target));
    if source.is_file() && new_settings.exists() {
        return Err(format!("The import settings of another {to} are there already: delete that file first"));
    }
    // A .gltf finds its textures next to it. (A .glb contains them.)
    let is_gltf = |path: &Path| path.extension().is_some_and(|e| e.eq_ignore_ascii_case("gltf"));
    if source.is_file() {
        let folder = source.parent().unwrap_or(root);
        let neighbours = std::fs::read_dir(folder).map_err(|e| e.to_string())?;
        if neighbours.flatten().any(|entry| is_gltf(&entry.path())) {
            return Err("Files next to a .gltf belong together: move the whole folder".into());
        }
    }

    // Prepare everything that can fail before touching a file.
    let levels = references::retarget_on_disk(root, from, to, not).map_err(|e| format!("Nothing moved: {e}"))?;
    std::fs::rename(&source, &target).map_err(|e| format!("Can't move {from}: {e}"))?;
    if its_settings.is_file() {
        if let Err(e) = std::fs::rename(&its_settings, &new_settings) {
            let back = std::fs::rename(&target, &source);
            let where_now = if back.is_ok() { "Nothing moved" } else { "Moved without them" };
            return Err(format!("{where_now}: can't move {from}'s import settings: {e}"));
        }
    }
    let mut corrected = Corrected::default();
    for (path, text) in &levels {
        // It may be inside what just moved.
        let path = match path.strip_prefix(&source) {
            Ok(rest) if rest.as_os_str().is_empty() => target.clone(),
            Ok(rest) => target.join(rest),
            Err(_) => path.clone(),
        };
        // One that can't be written doesn't stop the others.
        match write_safely(&path, text) {
            Ok(()) => corrected.files += 1,
            Err(e) => {
                error!("Moved {from} to {to}, but couldn't correct {e}");
                let path = path.strip_prefix(root).unwrap_or(&path);
                corrected.failed.push(path.to_string_lossy().replace('\\', "/"));
            }
        }
    }
    Ok(corrected)
}

/// A file's name and the ending that says what kind it is:
/// `("sofa", ".glb")`, `("Hall", ".prefab.ron")`, `("Tape", ".data.ron")`.
pub(crate) fn split_ending(name: &str) -> (&str, &str) {
    let lower = name.to_ascii_lowercase();
    for ending in [LEVEL_EXTENSION, PREFAB_EXTENSION, DATA_EXTENSION, STATES_EXTENSION, SEQUENCE_EXTENSION, MATERIAL_EXTENSION, BLOCK_GROUP_EXTENSION, PARTICLE_SYSTEM_EXTENSION, TABLE_EXTENSION, CURVE_EXTENSION, PHYSICS_MATERIAL_EXTENSION] {
        let ending = format!(".{ending}");
        if lower.ends_with(&ending) && lower.len() > ending.len() {
            return name.split_at(name.len() - ending.len());
        }
    }
    match name.rfind('.') {
        Some(dot) if dot > 0 => name.split_at(dot),
        _ => (name, ""),
    }
}

/// Where a copy of `path` goes beside it, as Unreal names one: "sofa.glb" gives
/// "sofa2.glb", "bed2.glb" gives "bed3.glb", or the next number that's free.
pub(crate) fn copy_name(path: &str, taken: impl Fn(&str) -> bool) -> String {
    let (stem, ending) = split_ending(file_name(path));
    let base = stem.trim_end_matches(|c: char| c.is_ascii_digit());
    let (base, number) = match stem[base.len()..].parse::<u64>() {
        Ok(number) => (base, number),
        Err(_) => (stem, 1),
    };
    (number + 1..)
        .map(|n| join(parent(path), &format!("{base}{n}{ending}")))
        .find(|copy| !taken(copy))
        .unwrap_or_default()
}

/// Copies a file beside it (Unreal's Duplicate). What it names stays the same:
/// a copy of a level uses the same models. `unsaved`: what it says with the changes not
/// saved yet, for the copy to have too. Gives the copy's path.
fn duplicate_on_disk(root: &Path, path: &str, unsaved: Option<&String>) -> Result<String, String> {
    let source = root.join(path);
    if !source.is_file() {
        return Err(format!("Only files can be duplicated, {path} isn't one"));
    }
    let level = is_level(path);
    let built = |copy: &str| built_data(&root.join(copy)).iter().any(|(file, _)| file.exists());
    let taken = |copy: &str| root.join(copy).exists() || settings_file(&root.join(copy)).exists() || (level && built(copy));
    let copy = copy_name(path, taken);
    // Its import settings first: with only those copied, nothing else has changed.
    let settings = settings_file(&source);
    if settings.is_file() {
        std::fs::copy(&settings, settings_file(&root.join(&copy))).map_err(|e| format!("Can't copy {path}'s import settings: {e}"))?;
    }
    // A level's lightmaps and navigation mesh too: the copy's objects are where
    // they were built from (the copy's mesh is of the same objects).
    for ((file, what), (copied, _)) in built_data(&source).into_iter().zip(built_data(&root.join(&copy))) {
        if level && file.is_file() {
            std::fs::copy(&file, copied).map_err(|e| format!("Can't copy {path}'s {what}: {e}"))?;
        }
    }
    match unsaved {
        Some(text) => write_safely(&root.join(&copy), text)?,
        None => std::fs::copy(&source, root.join(&copy)).map(drop).map_err(|e| format!("Can't copy {path}: {e}"))?,
    }
    Ok(copy)
}

/// Makes a data asset of `kind` in `folder`, all at its defaults, under a name that's
/// free. Gives its path.
fn new_data_asset(root: &Path, folder: &str, kind: &str) -> Result<String, String> {
    if is_fixed(folder) {
        return Err("Levels and C++ classes have folders of their own".into());
    }
    let first = join(folder, &format!("New {kind}.{DATA_EXTENSION}"));
    check_name(file_name(&first))?;
    let taken = |path: &str| root.join(path).exists();
    let path = if taken(&first) { copy_name(&first, taken) } else { first };
    DataText::new(kind).save(&root.join(&path)).map_err(|why| format!("Can't create {path}: {why}"))?;
    Ok(path)
}

/// Makes an Animation States file with nothing in it yet in `folder`, as Unreal's new
/// Animation Blueprint has an empty graph.
fn new_states_asset(root: &Path, folder: &str) -> Result<String, String> {
    if is_fixed(folder) {
        return Err("Levels and C++ classes have folders of their own".into());
    }
    let first = join(folder, &format!("New Animation States.{STATES_EXTENSION}"));
    let taken = |path: &str| root.join(path).exists();
    let path = if taken(&first) { copy_name(&first, taken) } else { first };
    write_safely(&root.join(&path), &AnimationStates::default().to_text()).map_err(|why| format!("Can't create {why}"))?;
    Ok(path)
}

/// Makes a sequence with no tracks yet in `folder`, as Unreal's new Level Sequence is empty.
pub(crate) fn new_sequence_asset(root: &Path, folder: &str) -> Result<String, String> {
    if is_fixed(folder) {
        return Err("Levels and C++ classes have folders of their own".into());
    }
    let first = join(folder, &format!("New Sequence.{SEQUENCE_EXTENSION}"));
    let taken = |path: &str| root.join(path).exists();
    let path = if taken(&first) { copy_name(&first, taken) } else { first };
    let name = shown_name(&path, Some(ContentKind::Sequence));
    Sequence { name, ..default() }.save_ron(&root.join(&path)).map_err(|why| format!("Can't create {path}: {why}"))?;
    Ok(path)
}

/// Makes a material at its defaults (plain white, solid) in `folder`, as Unreal's new
/// Material is.
pub(crate) fn new_material_asset(root: &Path, folder: &str) -> Result<String, String> {
    if is_fixed(folder) {
        return Err("Levels and C++ classes have folders of their own".into());
    }
    crate::material_tab::write_new(root, folder, "New Material", &MaterialAsset::default())
}

/// Makes a new block group in `folder`: one input going out as it came, as Unreal's new
/// Material Function has. Gives its path.
pub(crate) fn new_block_group_asset(root: &Path, folder: &str) -> Result<String, String> {
    if is_fixed(folder) {
        return Err("Levels and C++ classes have folders of their own".into());
    }
    let group = MaterialAsset { kind: MaterialKind::BlockGroup, graph: Some(MaterialGraph::new_of(MaterialKind::BlockGroup)), ..MaterialAsset::default() };
    crate::material_tab::write_new(root, folder, "New Block Group", &group)
}

/// Makes an instance of the material at `parent` beside it, changing nothing of it yet, as
/// Unreal's Create Material Instance does. Gives its path.
pub(crate) fn new_instance_asset(root: &Path, parent: &str) -> Result<String, String> {
    let name = format!("{} Instance", shown_name(parent, Some(ContentKind::Material)));
    crate::material_tab::write_new(root, self::parent(parent), &name, &MaterialAsset::instance_of(parent))
}

/// The whole path of something in `assets/` on the disk, as Windows writes it.
fn disk_path(root: &Path, path: &str) -> String {
    let full = root.join(path);
    let full = std::path::absolute(&full).unwrap_or(full);
    let text = full.to_string_lossy().into_owned();
    if cfg!(windows) { text.replace('/', "\\") } else { text }
}

/// Opens the folder in Windows Explorer, with the file chosen in it.
fn show_in_explorer(root: &Path, path: &str) -> Result<(), String> {
    show_on_disk(Path::new(&disk_path(root, path)))
}

/// Opens Windows Explorer at `full`, a folder, or the folder of a file with
/// the file chosen in it. Never in a test or a run nobody is at.
fn show_on_disk(full: &Path) -> Result<(), String> {
    if cfg!(test) || nos_engine::settings::is_unattended() {
        return Ok(());
    }
    let is_file = full.is_file();
    let text = full.display().to_string();
    let mut command;
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let text = text.replace('/', "\\");
        command = std::process::Command::new("explorer");
        // Explorer wants the quotes after the comma.
        if is_file {
            command.raw_arg(format!("/select,\"{text}\""));
        } else {
            command.raw_arg(format!("\"{text}\""));
        }
    }
    #[cfg(not(windows))]
    {
        let folder = if is_file { full.parent().map_or(text.clone(), |p| p.display().to_string()) } else { text };
        command = std::process::Command::new("xdg-open");
        command.arg(folder);
    }
    command.spawn().map(drop).map_err(|e| format!("Can't open the folder: {e}"))
}

/// Opens the data file, the data table, the model, the texture or the sound at `path` in
/// its tab.
pub fn open_asset(world: &mut World, path: &str) {
    match kind_of(path) {
        ContentKind::Model => crate::model_tab::open(world, path),
        ContentKind::Image => crate::texture_tab::open(world, path),
        ContentKind::Sound => crate::sound_tab::open(world, path),
        ContentKind::AnimationStates => crate::states_tab::open(world, path),
        ContentKind::Sequence => crate::timeline::open(world, path),
        ContentKind::Material | ContentKind::BlockGroup => crate::material_tab::open(world, path),
        ContentKind::ParticleSystem => crate::particle_tab::open(world, path),
        ContentKind::DataTable => crate::table_tab::open(world, path),
        ContentKind::Curve => crate::curve_tab::open(world, path),
        ContentKind::PhysicsMaterial => crate::physics_material_tab::open(world, path),
        _ => crate::data_assets::open(world, path),
    }
}

/// Moves or renames a file or folder of `root`, and corrects what names it: the
/// files, the open level and the undo steps.
pub(crate) fn move_in_editor(world: &mut World, root: &Path, from: &str, to: &str) {
    let result = move_asset(root, from, to, &NotPaths::of(world));
    if result.is_ok() {
        let files = world.resource::<EditorState>().content.files_in(from);
        follow_move(world, from, to);
        crate::import::follow_move(world, from, to, &files);
        crate::import_settings::follow_move(world, from, to);
        crate::model_tab::follow_move(world, from, to);
        crate::texture_tab::follow_move(world, from, to);
        crate::sound_tab::follow_move(world, from, to);
        crate::states_tab::follow_move(world, from, to);
        crate::timeline::follow_move(world, from, to);
        crate::material_tab::follow_move(world, from, to);
        crate::particle_tab::follow_move(world, from, to);
    }
    let mut state = world.resource_mut::<EditorState>();
    state.content.scanned = false;
    let corrected = match result {
        Ok(corrected) => corrected,
        Err(error) => {
            state.toasts.fail(error);
            return;
        }
    };
    if let Some(folder) = after_move(&state.content.folder, from, to) {
        state.content.folder = folder;
    }
    let moved = format!("Moved {from} to {to} (files corrected: {})", corrected.files);
    if corrected.failed.is_empty() {
        state.toasts.info(moved);
    } else {
        state.toasts.push(ToastKind::Fail, moved, still_naming(&corrected.failed, from));
    }
}

/// Says which files still name `from`, the first few by name (the log has all,
/// with why).
fn still_naming(files: &[String], from: &str) -> String {
    const NAMED: usize = 5;
    let mut list = files[..files.len().min(NAMED)].join(", ");
    if files.len() > NAMED {
        list += &format!(" and {} more", files.len() - NAMED);
    }
    format!("Couldn't be written, so still naming {from}: {list}")
}

/// Corrects the open level, the open data assets and the undo steps after [`move_asset`].
pub fn follow_move(world: &mut World, from: &str, to: &str) {
    if world.contains_resource::<EditorState>() {
        crate::data_assets::follow_move(world, from, to);
        crate::table_tab::follow_move(world, from, to);
        crate::curve_tab::follow_move(world, from, to);
        crate::physics_material_tab::follow_move(world, from, to);
    }
    let correct = |path: &mut String| {
        if let Some(new) = after_move(path, from, to) {
            *path = new;
        }
    };
    let not = NotPaths::of(world);
    // The names of objects in a class's fields aren't paths, nor those of a table's rows.
    let follow_actor = |actor: &mut ActorData| {
        let mut names = not.take_names(actor);
        not.follow_tables(&actor.class, &mut names, from, to);
        actor.texts_mut().for_each(correct);
        actor.fields.extend(names);
    };
    let mut objects = world.query::<(
        &mut LevelObject,
        Option<&mut SoundSource>,
        Option<&mut Footsteps>,
        Option<&mut ActorData>,
    )>();
    for (mut object, sound, footsteps, actor) in objects.iter_mut(world) {
        // A Camera's and a Post Process Volume's shaders too.
        object.0.asset_paths_mut().into_iter().for_each(correct);
        if let Some(mut sound) = sound {
            correct(&mut sound.sound);
        }
        if let Some(mut footsteps) = footsteps {
            correct(&mut footsteps.0);
        }
        if let Some(mut actor) = actor {
            follow_actor(&mut actor);
        }
    }
    if let Some(mut history) = world.get_resource_mut::<EditorHistory>() {
        history.for_each_object(|data| {
            let mut actor = data.actor.take();
            data.asset_paths_mut().into_iter().for_each(correct);
            actor.iter_mut().for_each(follow_actor);
            data.actor = actor;
        });
    }
}

/// Opens the Delete from Assets window for a file or folder, with what uses it.
pub fn ask_delete(world: &mut World, path: String) {
    let root = assets_root();
    let open = references::open_level_file(world, &root);
    let refused = if path.is_empty() || FIXED.contains(&path.as_str()) {
        Some(format!("The engine needs {}", shown_name(&path, None)))
    } else if open.as_deref().is_some_and(|open| is_in(open, &path)) {
        Some(format!("{path} is the level that's open: open another one first"))
    } else if !root.join(&path).exists() {
        Some(format!("{path} isn't there any more"))
    } else {
        None
    };
    if let Some(refused) = refused {
        world.resource_mut::<EditorState>().toasts.fail(refused);
        return;
    }
    let users = references::referencers(world, &root, &path);
    let content = &mut world.resource_mut::<EditorState>().into_inner().content;
    let files = if root.join(&path).is_dir() {
        content.files.iter().filter(|f| is_in(&f.path, &path)).map(|f| f.path.clone()).collect()
    } else {
        vec![path.clone()]
    };
    content.deleting = Some(Deleting { path, files, users, replacement: None });
}

/// Deletes a file or folder after the Delete from Assets window, in the files and
/// in the open level.
pub fn delete_asset(world: &mut World, path: &str, replace_with: Option<&str>) {
    let result = delete_on_disk(&assets_root(), path, replace_with, &NotPaths::of(world)).map(|files| match replace_with {
        Some(to) => {
            let objects = references::retarget_open_level(world, path, to);
            format!("Deleted {path}, {to} in its place (files corrected: {files}, objects in the open level: {objects})")
        }
        None => format!("Deleted {path}"),
    });
    if result.is_ok() {
        if let Some(to) = replace_with {
            crate::data_assets::retarget(world, path, to);
            crate::table_tab::retarget(world, path, to);
            crate::timeline::retarget(world, path, to);
        }
        crate::data_assets::close_deleted(world, path);
        crate::table_tab::close_deleted(world, path);
        crate::curve_tab::close_deleted(world, path);
        crate::physics_material_tab::close_deleted(world, path);
        crate::model_tab::close_deleted(world, path);
        crate::texture_tab::close_deleted(world, path);
        crate::sound_tab::close_deleted(world, path);
        crate::states_tab::close_deleted(world, path);
        crate::timeline::close_deleted(world, path);
        crate::material_tab::close_deleted(world, path);
        crate::particle_tab::close_deleted(world, path);
        let files = world.resource::<EditorState>().content.files_in(path);
        crate::import::follow_delete(world, path, &files);
    }
    let mut state = world.resource_mut::<EditorState>();
    if result.is_ok() && state.content.selected.as_deref().is_some_and(|s| is_in(s, path)) {
        state.content.selected = None;
    }
    state.content.scanned = false;
    state.toasts.result(result);
}

// ---------------------------------------------------------------------------
// Panel
// ---------------------------------------------------------------------------

/// Dragged out of the Content Browser: the path of a file or folder, and what it is
/// ("Model", "Folder"; a data asset's kind of data).
#[derive(Clone)]
pub struct DraggedAsset {
    pub path: String,
    pub what: String,
}

/// An asset on its way into the level. See [`place_assets`].
pub struct Placing {
    pub path: String,
    /// Where in the viewport (render-target pixels); the middle if `None`.
    pub pixel: Option<Vec2>,
    pub animated: bool,
}

type Pictures<'a> = &'a mut dyn FnMut(&str, ContentKind) -> Picture;

pub(crate) fn shown_name(path: &str, kind: Option<ContentKind>) -> String {
    let name = file_name(path);
    if let Some(class) = class_in(path) {
        return class.to_owned();
    }
    let name = match kind {
        _ if path.is_empty() => "Assets",
        _ if path == CLASSES_FOLDER => CLASSES_NAME,
        Some(ContentKind::Prefab) => name.strip_suffix(&format!(".{PREFAB_EXTENSION}")).unwrap_or(name),
        Some(ContentKind::Data) => name.strip_suffix(&format!(".{DATA_EXTENSION}")).unwrap_or(name),
        Some(ContentKind::AnimationStates) => name.strip_suffix(&format!(".{STATES_EXTENSION}")).unwrap_or(name),
        Some(ContentKind::Sequence) => name.strip_suffix(&format!(".{SEQUENCE_EXTENSION}")).or_else(|| name.strip_suffix(".ron")).unwrap_or(name),
        Some(ContentKind::Material) => name.strip_suffix(&format!(".{MATERIAL_EXTENSION}")).unwrap_or(name),
        Some(ContentKind::BlockGroup) => name.strip_suffix(&format!(".{BLOCK_GROUP_EXTENSION}")).unwrap_or(name),
        Some(ContentKind::ParticleSystem) => name.strip_suffix(&format!(".{PARTICLE_SYSTEM_EXTENSION}")).unwrap_or(name),
        Some(ContentKind::DataTable) => name.strip_suffix(&format!(".{TABLE_EXTENSION}")).unwrap_or(name),
        Some(ContentKind::Curve) => name.strip_suffix(&format!(".{CURVE_EXTENSION}")).unwrap_or(name),
        Some(ContentKind::PhysicsMaterial) => name.strip_suffix(&format!(".{PHYSICS_MATERIAL_EXTENSION}")).unwrap_or(name),
        Some(ContentKind::Level) => name.strip_suffix(&format!(".{LEVEL_EXTENSION}")).unwrap_or(name),
        Some(_) => name.rsplit_once('.').map_or(name, |(stem, _)| stem),
        None => name,
    };
    // "coffee_table" next to "Breakfast Bar".
    let name = name.replace('_', " ");
    let mut letters = name.chars();
    letters.next().map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect())
}

/// A C++ class isn't a file of the assets: dropped on a folder, nothing happens.
fn into_folder(path: &str, folder: &str) -> Option<Action> {
    (class_in(path).is_none() && parent(path) != folder && path != folder).then(|| Action::Move {
        from: path.to_owned(),
        to: join(folder, file_name(path)),
    })
}

/// Dragging it, dropping on it (folders), and its right-click menu.
fn handle(
    ui: &egui::Ui,
    content: &mut Content,
    response: &egui::Response,
    path: &str,
    kind: Option<ContentKind>,
) -> Option<Action> {
    let mut action = None;
    let folder = kind.is_none();
    let movable = !path.is_empty() && !is_fixed(path);
    if movable || kind.is_some_and(ContentKind::can_place) {
        if response.drag_started() {
            response.dnd_set_drag_payload(DraggedAsset { path: path.to_owned(), what: content.what_is(path, kind) });
        }
        if response.dragged() {
            let icon = kind.map_or(icons::FOLDER, ContentKind::icon);
            theme::drag_label(ui, icon, &shown_name(path, kind));
        }
    }
    // Assets go into folders; a C++ class only into the level.
    if folder && path != CLASSES_FOLDER {
        if response.dnd_hover_payload::<DraggedAsset>().is_some_and(|dragged| class_in(&dragged.path).is_none()) {
            theme::drop_mark(ui, response.rect);
        }
        if let Some(dragged) = response.dnd_release_payload::<DraggedAsset>() {
            action = into_folder(&dragged.path, path);
        }
    }
    response.context_menu(|ui| {
        action = menu(ui, content, path, kind).or(action.take());
    });
    action
}

/// The right-click menu shown without a right-click, for screenshots
/// (`--asset-menu`), until something is clicked.
fn forced_menu(ui: &egui::Ui, content: &mut Content, response: &egui::Response, path: &str, kind: Option<ContentKind>) -> Option<Action> {
    if content.menu_open.as_deref() != Some(path) {
        return None;
    }
    let ctx = ui.ctx().clone();
    let shown = theme::menu_at(&ctx, egui::Id::new("forced_asset_menu"), response.rect.center(), |ui| menu(ui, content, path, kind));
    if shown.inner.is_some() || ctx.input(|i| i.pointer.any_pressed()) && !shown.response.hovered() {
        content.menu_open = None;
    }
    shown.inner
}

/// The right-click menu of a file or folder, as Unreal's Content Browser.
fn menu(ui: &mut egui::Ui, content: &mut Content, path: &str, kind: Option<ContentKind>) -> Option<Action> {
    let mut action = None;
    let movable = !path.is_empty() && !is_fixed(path);
    // A line of the menu, as Unreal's.
    let entry = |ui: &mut egui::Ui, icon: &str, label: &str, keys: &str, enabled: bool| {
        theme::menu_row(ui, icon, label, keys, enabled).clicked()
    };
    ui.set_min_width(260.0);
    let own = || path.to_owned();
    let removable = !path.is_empty() && !FIXED.contains(&path);
    // The person's keys (Preferences > Shortcuts).
    let keymap = crate::shortcuts::keymap(ui.ctx());
    let keys = |command| keymap.text(crate::shortcuts::Command::Menu(command));
    use crate::menu::MenuCommand;
    let (rename_keys, duplicate_keys, delete_keys) = (keys(MenuCommand::Rename), keys(MenuCommand::Duplicate), keys(MenuCommand::Delete));
    if let Some(class) = class_in(path) {
        return class_menu(ui, content, class);
    }
    if path == CLASSES_FOLDER {
        heading(ui, "C++");
        if entry(ui, icons::FILE_PLUS, "New C++ Class...", "", true) {
            action = Some(Action::NewCppClass);
        }
        heading(ui, "ON DISK");
        let folder = content.classes.entries.iter().find_map(|e| e.files.header.as_ref()?.parent().map(Path::to_path_buf));
        let folder = folder.unwrap_or_else(nos_engine::project::project_dir);
        if entry(ui, icons::FOLDER_OPEN, "Show in Folder", "", true) {
            action = Some(Action::ShowOnDisk(folder));
        }
        return action;
    }
    if let Some(kind) = kind {
        // What this kind of asset does, then Unreal's sections.
        if kind == ContentKind::Sound || kind.can_place() {
            heading(ui, "USE");
        }
        if kind == ContentKind::Sound && entry(ui, icons::PLAY, "Listen", "", true) {
            action = Some(Action::Listen(own()));
        }
        if kind.can_place() {
            // In the middle of the view; or drag it there.
            if entry(ui, icons::PLUS, "Place in the level", "", true) {
                action = Some(Action::Place(own()));
            }
        }
        if kind == ContentKind::Model && entry(ui, icons::PERSON, "Place animated", "", true) {
            action = Some(Action::PlaceAnimated(own()));
        }
        heading(ui, "EDIT");
        let edit = match kind {
            ContentKind::Level => Some((icons::FOLDER_OPEN, "Open Level", Action::OpenLevel(own()))),
            ContentKind::Sequence => Some((icons::FILM_STRIP, "Open in Timeline", Action::OpenSequence(own()))),
            ContentKind::Data | ContentKind::AnimationStates | ContentKind::Material | ContentKind::BlockGroup | ContentKind::ParticleSystem | ContentKind::DataTable | ContentKind::Curve | ContentKind::PhysicsMaterial => Some((kind.icon(), "Open", Action::Open(own()))),
            ContentKind::Model | ContentKind::Image | ContentKind::Sound if ImportSettings::usual(path).is_some() => Some((kind.icon(), "Open", Action::Open(own()))),
            _ => None,
        };
        let settings = ImportSettings::usual(path).map(|_| (icons::SLIDERS, "Import Settings", Action::ImportSettings(own())));
        let instance = (kind == ContentKind::Material).then(|| (icons::STACK_PLUS, "New Instance", Action::NewInstance(own())));
        for (icon, label, then) in edit.into_iter().chain(instance).chain(settings) {
            if entry(ui, icon, label, "", true) {
                action = Some(then);
            }
        }
        // A data table from the CSV it was made from (the Data Table tab says if it wasn't).
        if matches!(kind, ContentKind::Model | ContentKind::Image | ContentKind::Sound | ContentKind::Video | ContentKind::DataTable) && entry(ui, icons::DOWNLOAD_SIMPLE, "Reimport", "", true) {
            action = Some(Action::Reimport(own()));
        }
        if entry(ui, icons::PENCIL_SIMPLE, "Rename", &rename_keys, movable) {
            content.naming = Some((Some(own()), file_name(path).to_owned()));
        }
        if entry(ui, icons::COPY, "Duplicate", &duplicate_keys, true) {
            action = Some(Action::Duplicate(own()));
        }
        if entry(ui, icons::TRASH, "Delete", &delete_keys, true) {
            action = Some(Action::Delete(own()));
        }
        heading(ui, "ON DISK");
        if entry(ui, icons::FOLDER_OPEN, "Show in Folder", "", true) {
            action = Some(Action::ShowInExplorer(own()));
        }
        if entry(ui, icons::CLIPBOARD_TEXT, "Copy Path", "", true) {
            action = Some(Action::CopyFilePath(own()));
        }
        // Unreal's Reference Viewer and Size Map, not there yet.
        heading(ui, "FIND");
        entry(ui, icons::GRAPH, "Where It's Used...", "Alt+Shift+R", false);
        entry(ui, icons::CHART_PIE, "Sizes...", "Alt+Shift+M", false);
    } else {
        heading(ui, "FOLDER");
        let fixed = is_fixed(path);
        if entry(ui, icons::FOLDER_PLUS, "New Folder", "", !fixed) {
            action = Some(Action::AskFolder(own()));
        }
        if !fixed {
            action = new_data_menu(ui, content, path, "New Data File").or(action);
            if entry(ui, ContentKind::AnimationStates.icon(), "New Animation States", "", true) {
                action = Some(Action::NewStates(own()));
            }
            if entry(ui, ContentKind::Sequence.icon(), "New Sequence", "", true) {
                action = Some(Action::NewSequence(own()));
            }
            if entry(ui, ContentKind::Material.icon(), "New Material", "", true) {
                action = Some(Action::NewMaterial(own()));
            }
            if entry(ui, ContentKind::BlockGroup.icon(), "New Block Group", "", true) {
                action = Some(Action::NewBlockGroup(own()));
            }
            if entry(ui, ContentKind::ParticleSystem.icon(), "New Particle System", "", true) {
                action = Some(Action::NewParticleSystem(own()));
            }
            action = new_curve_menu(ui, path, "New Curve").or(action);
            if entry(ui, ContentKind::PhysicsMaterial.icon(), "New Physics Material", "", true) {
                action = Some(Action::NewPhysicsMaterial(own()));
            }
        }
        if entry(ui, icons::DOWNLOAD_SIMPLE, "Import Here...", "", !fixed) {
            action = Some(Action::Import(own()));
        }
        if removable {
            if entry(ui, icons::PENCIL_SIMPLE, "Rename", &rename_keys, movable) {
                content.naming = Some((Some(own()), file_name(path).to_owned()));
            }
            if entry(ui, icons::TRASH, "Delete", &delete_keys, true) {
                action = Some(Action::Delete(own()));
            }
        }
        // No "Move to", as in Unreal: drag it onto a folder.
        heading(ui, "ON DISK");
        if entry(ui, icons::FOLDER_OPEN, "Show in Folder", "", true) {
            action = Some(Action::ShowInExplorer(own()));
        }
    }
    action
}

/// The submenu that makes a data asset in `folder`: the kinds of data the game has, with
/// a search box for many; with none, how a game declares one.
fn new_data_menu(ui: &mut egui::Ui, content: &mut Content, folder: &str, label: &str) -> Option<Action> {
    const MANY: usize = 12;
    let mut action = None;
    let shown = theme::submenu(ui, ContentKind::Data.icon(), label, |ui| {
        if content.data_kinds.is_empty() {
            ui.set_max_width(330.0);
            ui.label("The game has no kinds of data yet.");
            let how = "In C++: a struct of nos::GameData with its fields, listed in NOS_GAME_CLASSES with NOS_DATA(MyData). \
                       In Rust: a struct with GameData, and add_data::<MyData>().";
            ui.add(egui::Label::new(egui::RichText::new(how).color(theme::TEXT_DIM)).wrap());
            return;
        }
        ui.set_min_width(200.0);
        let mut find = String::new();
        if content.data_kinds.len() > MANY {
            theme::search_field(ui, &mut content.kind_search, "Search", f32::INFINITY);
            find = content.kind_search.trim().to_lowercase();
        }
        egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
            let found: Vec<&String> = content.data_kinds.iter().filter(|kind| kind.to_lowercase().contains(&find)).collect();
            for kind in &found {
                if theme::menu_row(ui, ContentKind::Data.icon(), kind, "", true).clicked() {
                    action = Some(Action::NewData { folder: folder.to_owned(), kind: (*kind).clone() });
                }
            }
            if found.is_empty() {
                ui.weak("No kind of data with that name");
            }
        });
    });
    if action.is_some() || shown.inner.is_none() {
        content.kind_search.clear();
    }
    action
}

/// The submenu that makes a curve in `folder`: a number, a vector or a colour curve
/// (Unreal: Curve Float, Curve Vector, Curve Linear Color).
fn new_curve_menu(ui: &mut egui::Ui, folder: &str, label: &str) -> Option<Action> {
    let mut action = None;
    theme::submenu(ui, ContentKind::Curve.icon(), label, |ui| {
        ui.set_min_width(170.0);
        let kinds = [
            (CurveKind::Number, "A number over time, read with curves.value: a flicker, a fade"),
            (CurveKind::Vector, "X, Y and Z over time, read with curves.vector"),
            (CurveKind::Colour, "A colour and its alpha over time, read with curves.colour"),
        ];
        for (kind, hint) in kinds {
            if theme::menu_row(ui, ContentKind::Curve.icon(), crate::curve_tab::kind_name(kind), "", true).on_hover_text(hint).clicked() {
                action = Some(Action::NewCurve { folder: folder.to_owned(), kind });
            }
        }
    });
    action
}

/// The right-click menu of a class in C++ Classes: place it, open its code,
/// make another.
fn class_menu(ui: &mut egui::Ui, content: &Content, class: &str) -> Option<Action> {
    let mut action = None;
    let entry = |ui: &mut egui::Ui, icon: &str, label: &str, enabled: bool| theme::menu_row(ui, icon, label, "", enabled).clicked();
    let files = content.classes.get(class).map(|e| e.files.clone()).unwrap_or_default();
    heading(ui, "USE");
    if entry(ui, icons::PLUS, "Place in the level", true) {
        action = Some(Action::Place(class_path(class)));
    }
    heading(ui, "CODE");
    for (file, ending) in [(&files.header, "h"), (&files.source, "cpp")] {
        let name = file.as_ref().and_then(|f| f.file_name()).map_or_else(|| format!("{class}.{ending}"), |f| f.to_string_lossy().into_owned());
        if entry(ui, icons::CODE, &format!("Open {name}"), file.is_some()) {
            action = file.clone().map(|f| Action::OpenCode(vec![f]));
        }
    }
    if entry(ui, icons::FILE_PLUS, "New C++ Class...", true) {
        action = Some(Action::NewCppClass);
    }
    heading(ui, "ON DISK");
    if let Some(header) = &files.header {
        if entry(ui, icons::FOLDER_OPEN, "Show in Folder", true) {
            action = Some(Action::ShowOnDisk(header.clone()));
        }
        if entry(ui, icons::CLIPBOARD_TEXT, "Copy Path", true) {
            action = Some(Action::CopyText(header.display().to_string()));
        }
    }
    action
}

/// A section's name in a menu, as Unreal's.
fn heading(ui: &mut egui::Ui, text: &str) {
    ui.add_space(3.0);
    ui.label(egui::RichText::new(text).small().strong().color(theme::TEXT_DIM));
}

fn folder_tree(ui: &mut egui::Ui, content: &mut Content, at: &str, depth: usize) -> Option<Action> {
    let inside: Vec<String> =
        content.folders.iter().filter(|f| parent(f) == at).cloned().collect();
    let open = content.open.contains(at);
    let row = Row {
        depth,
        open: (!inside.is_empty()).then_some(open),
        icon: if open && !inside.is_empty() { icons::FOLDER_OPEN } else { icons::FOLDER },
        color: theme::kind::FOLDER,
        text: &shown_name(at, None),
        note: "",
        selected: content.folder == at,
        faded: false,
        room: 0.0,
    };
    let (response, arrow) = row.show(ui, egui::Id::new(("content_folder", at)));
    if arrow || response.double_clicked() {
        if !content.open.remove(at) {
            content.open.insert(at.to_owned());
        }
    }
    let mut action = handle(ui, content, &response, at, None);
    if response.clicked() && !arrow {
        action = Some(Action::Show(at.to_owned()));
    }
    if open {
        for folder in &inside {
            action = folder_tree(ui, content, folder, depth + 1).or(action);
        }
    }
    action
}

/// What a data asset's tooltip says under its name: the kind of data it is.
fn about_data(path: &str, data_kind: &str) -> String {
    match data_kind {
        "" => format!("{} that can't be read · {path}", ContentKind::Data.label()),
        kind => format!("{} ({kind}) · {path}", ContentKind::Data.label()),
    }
}

/// A card with a picture and a name.
/// `about`: the line under its name in its tooltip, if not its kind and path.
/// `unsaved`: marked with a `*`.
fn tile(
    ui: &mut egui::Ui,
    path: &str,
    kind: Option<ContentKind>,
    size: f32,
    selected: bool,
    pictures: Pictures,
    (about, unsaved): (Option<&str>, bool),
) -> egui::Response {
    let (_, rect) = ui.allocate_space(egui::vec2(size, size + 40.0));
    let id = egui::Id::new(("content_tile", path));
    let response = ui.interact(rect, id, egui::Sense::click_and_drag());
    let name = shown_name(path, kind) + if unsaved { "*" } else { "" };
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &name));
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let picture = match kind {
        Some(kind) => pictures(path, kind),
        None => Picture::Icon(icons::FOLDER, theme::kind::FOLDER),
    };
    let painter = ui.painter();
    let color = kind.map_or(theme::kind::FOLDER, ContentKind::color);
    let fill = if selected {
        theme::SELECTED
    } else if response.hovered() {
        theme::BG_HOVER
    } else if kind.is_some() {
        theme::BG_WIDGET
    } else {
        egui::Color32::TRANSPARENT
    };
    painter.rect_filled(rect, 6.0, fill);
    let top = egui::Rect::from_min_size(rect.min, egui::vec2(size, size)).shrink(4.0);
    if kind.is_some() {
        painter.rect_filled(top, 4.0, theme::BG_THUMB);
    }
    crate::thumbs::paint(painter, top, &picture, size * if kind.is_some() { 0.42 } else { 0.72 });
    // What kind it is: its small icon in the picture's corner (a picture
    // drawn as the kind's icon already says it).
    if let Some(kind) = kind.filter(|_| !matches!(picture, Picture::Icon(..))) {
        let at = top.right_bottom() - egui::vec2(4.0, 3.0);
        painter.text(at, egui::Align2::RIGHT_BOTTOM, kind.icon(), egui::FontId::proportional(13.0), color);
    }
    let font = egui::FontId::proportional(12.0);
    let galley = theme::fitted(ui, &name, font, theme::TEXT, size - 10.0, 2);
    let at = rect.left_top() + egui::vec2(6.0, size + 2.0);
    ui.painter().galley(at, galley, theme::TEXT);
    match kind {
        Some(kind) if !ui.ctx().dragged_id().is_some_and(|d| d == id) => response.on_hover_ui(|ui| {
            ui.label(egui::RichText::new(&name).strong());
            ui.weak(about.map_or_else(|| format!("{} · {path}", kind.label()), str::to_owned));
            match kind {
                ContentKind::Level | ContentKind::Sequence | ContentKind::Data | ContentKind::AnimationStates | ContentKind::Material | ContentKind::BlockGroup | ContentKind::ParticleSystem => ui.weak("Double-click to open"),
                ContentKind::Model => ui.weak("Drag into the level; double-click to open"),
                ContentKind::CppClass => ui.weak("Drag into the level; double-click to open its code"),
                _ if kind.can_place() => ui.weak("Drag into the level, or double-click"),
                _ => ui.weak("Choose it in the settings of an object"),
            };
        }),
        _ => response,
    }
}

fn naming_window(ctx: &egui::Context, content: &mut Content) -> Option<Action> {
    let (existing, mut name) = content.naming.take()?;
    let (mut open, mut done) = (true, false);
    egui::Window::new(if existing.is_some() { "Rename" } else { "New folder" })
        // Over the Content Drawer too.
        .order(egui::Order::Foreground)
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
        .show(ctx, |ui| {
            let place = existing.as_deref().map_or(content.folder.as_str(), parent);
            ui.label(format!("In {}", join("Assets", place).trim_end_matches('/')));
            let edit = ui.text_edit_singleline(&mut name);
            done = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            // The name typed takes the old one's place, its ending stays.
            // (It has gained the focus in the frame that asks for it, not in the next.)
            edit.request_focus();
            if edit.gained_focus() {
                let stem = split_ending(&name).0.chars().count();
                if let Some(mut typing) = egui::TextEdit::load_state(ctx, edit.id) {
                    let all = egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(stem));
                    typing.cursor.set_char_range(Some(all));
                    typing.store(ctx, edit.id);
                }
            }
            done |= ui.button("OK").clicked();
        });
    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) || !open {
        return None;
    }
    if !done {
        content.naming = Some((existing, name));
        return None;
    }
    let name = name.trim();
    let Some(from) = existing else {
        return Some(Action::NewFolder(join(&content.folder, name)));
    };
    // Keep the ending, which says what kind of file it is.
    let is_file = content.files.iter().any(|f| f.path == from);
    let ending = split_ending(file_name(&from)).1;
    let name = match is_file && !name.ends_with(ending) {
        true => format!("{name}{ending}"),
        false => name.to_owned(),
    };
    let to = join(parent(&from), &name);
    (to != from).then_some(Action::Move { from, to })
}

/// Delete from Assets (Unreal's Delete Assets window): what's to go, what uses
/// it, and Delete, or Replace and Delete and Delete Anyway (its Replace
/// References and Force Delete).
fn delete_window(ctx: &egui::Context, content: &mut Content) -> Option<Action> {
    let Content { deleting, files, .. } = content;
    let state = deleting.as_mut()?;
    let one_file = state.files.len() == 1 && state.files[0] == state.path;
    let kind = kind_of(file_name(&state.path));
    let can_replace = one_file && state.users.iter().any(Referencer::can_replace);
    let (mut open, mut chosen) = (true, None);
    egui::Window::new("Delete from Assets")
        // Over the Content Drawer too.
        .order(egui::Order::Foreground)
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .default_width(420.0)
        .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
        .show(ctx, |ui| {
            heading(ui, "TO DELETE");
            egui::ScrollArea::vertical().id_salt("pending").max_height(110.0).show(ui, |ui| {
                if state.files.is_empty() {
                    ui.weak(format!("{} (an empty folder)", state.path));
                }
                for file in &state.files {
                    let kind = kind_of(file_name(file));
                    ui.label(format!("{}  {file}", kind.icon()));
                }
            });
            ui.separator();
            if state.users.is_empty() {
                ui.label("Nothing uses it.");
            } else {
                heading(ui, "USED BY");
                egui::ScrollArea::vertical().id_salt("referencers").max_height(150.0).show(ui, |ui| {
                    for user in &state.users {
                        let (name, about) = references::describe(user);
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new(name).strong());
                            ui.weak(about);
                        });
                    }
                });
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new(
                        "Delete Anyway leaves what uses it without it: an object loses its model, \
                         sound or texture.",
                    )
                    .color(theme::TEXT_DIM),
                );
                if can_replace {
                    ui.horizontal(|ui| {
                        ui.label("Replace with");
                        let shown = state.replacement.as_deref().unwrap_or("Choose an asset...");
                        egui::ComboBox::from_id_salt("replacement")
                            .selected_text(shown)
                            .width(260.0)
                            .show_ui(ui, |ui| {
                                for file in files.iter().filter(|f| f.kind == kind && f.path != state.path) {
                                    let on = state.replacement.as_ref() == Some(&file.path);
                                    if ui.radio(on, &file.path).clicked() {
                                        state.replacement = Some(file.path.clone());
                                        ui.close_menu();
                                    }
                                }
                            });
                    });
                }
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let confirm = |replace_with| Action::ConfirmDelete { path: state.path.clone(), replace_with };
                if state.users.is_empty() {
                    if ui.button("Delete").clicked() {
                        chosen = Some(Some(confirm(None)));
                    }
                } else {
                    let replace = egui::Button::new("Replace and Delete");
                    let hint = if can_replace {
                        "What uses it uses the asset chosen above instead"
                    } else {
                        "Only for one file, used by levels or prefabs"
                    };
                    let enabled = can_replace && state.replacement.is_some();
                    if ui.add_enabled(enabled, replace).on_hover_text(hint).on_disabled_hover_text(hint).clicked() {
                        chosen = Some(Some(confirm(state.replacement.clone())));
                    }
                    if ui.button("Delete Anyway").clicked() {
                        chosen = Some(Some(confirm(None)));
                    }
                }
                if ui.button("Cancel").clicked() {
                    chosen = Some(None);
                }
            });
        });
    if !open || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        chosen = Some(None);
    }
    let action = chosen?;
    *deleting = None;
    action
}

/// Assets > Meshes > Kitchen
fn breadcrumbs(ui: &mut egui::Ui, content: &mut Content) -> Option<Action> {
    let mut steps = vec![String::new()];
    if content.folder == CLASSES_FOLDER {
        steps = vec![CLASSES_FOLDER.to_owned()];
    }
    for part in content.folder.split('/').filter(|p| !p.is_empty() && *p != CLASSES_FOLDER) {
        steps.push(join(steps.last().map_or("", String::as_str), part));
    }
    let mut action = None;
    ui.spacing_mut().item_spacing.x = 2.0;
    for (i, step) in steps.iter().enumerate() {
        if i > 0 {
            ui.label(egui::RichText::new(icons::CARET_RIGHT).size(11.0).color(theme::TEXT_DIM));
        }
        let last = i + 1 == steps.len();
        let color = if last { egui::Color32::WHITE } else { theme::TEXT_DIM };
        let text = egui::RichText::new(shown_name(step, None)).color(color);
        let response = ui.add(egui::Button::new(text).fill(egui::Color32::TRANSPARENT));
        if response.clicked() {
            action = Some(Action::Show(step.clone()));
        }
        if step == CLASSES_FOLDER {
            continue;
        }
        if response.dnd_hover_payload::<DraggedAsset>().is_some_and(|dragged| class_in(&dragged.path).is_none()) {
            theme::drop_mark(ui, response.rect);
        }
        if let Some(dragged) = response.dnd_release_payload::<DraggedAsset>() {
            action = into_folder(&dragged.path, step);
        }
    }
    action
}

/// C++ Classes in the folder tree, below the assets (Unreal's, below Content).
fn classes_row(ui: &mut egui::Ui, content: &mut Content) -> Option<Action> {
    let row = Row {
        depth: 0,
        open: None,
        icon: icons::FOLDER,
        color: theme::kind::EVENT,
        text: CLASSES_NAME,
        note: "",
        selected: content.folder == CLASSES_FOLDER,
        faded: false,
        room: 0.0,
    };
    let (response, _) = row.show(ui, egui::Id::new("content_cpp_classes"));
    let response = response.on_hover_text("The game's C++ classes: drag one into the level");
    let mut action = handle(ui, content, &response, CLASSES_FOLDER, None);
    if response.clicked() {
        action = Some(Action::Show(CLASSES_FOLDER.to_owned()));
    }
    action
}

/// What C++ Classes shows: a tile for each class (its search too).
fn class_tiles(ui: &mut egui::Ui, content: &mut Content, pictures: Pictures) -> Option<Action> {
    let search = content.search.trim().to_lowercase();
    let entries: Vec<_> = content.classes.entries.iter().filter(|e| e.name.to_lowercase().contains(&search)).cloned().collect();
    if entries.is_empty() {
        ui.add_space(24.0);
        ui.vertical_centered(|ui| {
            ui.label(egui::RichText::new(if search.is_empty() {
                "The game has no C++ classes yet.\nTools > New C++ Class makes one."
            } else {
                "Nothing found in this folder"
            }).color(theme::TEXT_DIM));
        });
        return None;
    }
    let mut action = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
        for entry in &entries {
            let path = class_path(&entry.name);
            let selected = content.selected.as_deref() == Some(path.as_str());
            let about = entry.about();
            let response = tile(ui, &path, Some(ContentKind::CppClass), content.tile, selected, pictures, (Some(&about), false));
            if response.clicked() || response.secondary_clicked() {
                content.selected = Some(path.clone());
            }
            if selected && std::mem::take(&mut content.scroll_to_selected) {
                response.scroll_to_me(None);
            }
            action = handle(ui, content, &response, &path, Some(ContentKind::CppClass)).or(action.take());
            action = forced_menu(ui, content, &response, &path, Some(ContentKind::CppClass)).or(action.take());
            // As Unreal's: its header opens.
            if response.double_clicked() {
                action = Some(entry.code_file().map_or_else(|| Action::Place(path.clone()), |file| Action::OpenCode(vec![file])));
            }
        }
    });
    content.scroll_to_selected = false;
    action
}

fn panel(ui: &mut egui::Ui, content: &mut Content, editing: bool, pictures: Pictures) -> Option<Action> {
    let area = ui.max_rect();
    let mut action = naming_window(ui.ctx(), content).or(delete_window(ui.ctx(), content));
    ui.horizontal(|ui| {
        let allowed = editing && !is_fixed(&content.folder);
        let why_not = if editing { "Levels and C++ classes are made elsewhere" } else { "Not while playing" };
        ui.add_enabled_ui(allowed, |ui| {
            let new = ui.menu_button(format!("{}  New", icons::PLUS), |ui| {
                theme::menu_style(ui.style_mut());
                ui.set_min_width(200.0);
                if theme::menu_row(ui, icons::FOLDER_PLUS, "Folder", "", true).clicked() {
                    content.naming = Some((None, String::new()));
                }
                let folder = content.folder.clone();
                action = new_data_menu(ui, content, &folder, ContentKind::Data.label()).or(action.take());
                let states = ContentKind::AnimationStates;
                if theme::menu_row(ui, states.icon(), states.label(), "", true).on_hover_text("Which clips a model plays, chosen by values game code sets").clicked() {
                    action = Some(Action::NewStates(folder.clone()));
                }
                let sequence = ContentKind::Sequence;
                if theme::menu_row(ui, sequence.icon(), sequence.label(), "", true).on_hover_text("A cutscene: camera cuts, moves, clips, sounds, subtitle lines and events on a timeline, edited in the Timeline tab").clicked() {
                    action = Some(Action::NewSequence(folder.clone()));
                }
                let material = ContentKind::Material;
                if theme::menu_row(ui, material.icon(), material.label(), "", true).on_hover_text("How a surface looks, shown by as many objects as use it: chosen in their Materials, edited in the Material tab").clicked() {
                    action = Some(Action::NewMaterial(folder.clone()));
                }
                let group = ContentKind::BlockGroup;
                if theme::menu_row(ui, group.icon(), group.label(), "", true).on_hover_text("Blocks many materials use, with Group blocks: made in the Material tab").clicked() {
                    action = Some(Action::NewBlockGroup(folder.clone()));
                }
                let particles = ContentKind::ParticleSystem;
                if theme::menu_row(ui, particles.icon(), particles.label(), "", true).on_hover_text("Emitters played together, from a Particles object or by game code: edited in the Particle System tab").clicked() {
                    action = Some(Action::NewParticleSystem(folder.clone()));
                }
                action = new_curve_menu(ui, &folder, ContentKind::Curve.label()).or(action.take());
                let physics = ContentKind::PhysicsMaterial;
                if theme::menu_row(ui, physics.icon(), physics.label(), "", true).on_hover_text("What a surface is to physics: how it grips and bounces, and its surface type for footsteps and effects. Chosen on a material or an object's Collision").clicked() {
                    action = Some(Action::NewPhysicsMaterial(folder.clone()));
                }
            });
            new.response.on_hover_text("Make something in the folder that's open").on_disabled_hover_text(why_not);
            let import = ui.button(format!("{}  Import", icons::DOWNLOAD_SIMPLE));
            let hint = "Copy models, textures, sounds and videos from anywhere on the computer into the folder that's open, or drop them onto the window";
            if import.on_hover_text(hint).on_disabled_hover_text(why_not).clicked() {
                action = Some(Action::Import(content.folder.clone()));
            }
        });
        if theme::icon_button(ui, icons::ARROWS_CLOCKWISE, "Look for new files").clicked() {
            content.scanned = false;
        }
        ui.separator();
        // Scrolls if it's long, so that searching stays within reach.
        let width = (ui.available_width() - 480.0).max(80.0);
        egui::ScrollArea::horizontal()
            .id_salt("breadcrumbs")
            .max_width(width)
            .stick_to_right(true)
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .show(ui, |ui| {
                action = ui.horizontal(|ui| breadcrumbs(ui, content)).inner.or(action.take());
            });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().slider_width = 70.0;
            ui.add(egui::Slider::new(&mut content.tile, 64.0..=168.0).show_value(false))
                .on_hover_text("Size of the pictures");
            theme::search_field(ui, &mut content.search, "Search", 170.0);
            ui.spacing_mut().item_spacing.x = 2.0;
            for kind in [
                ContentKind::Level,
                ContentKind::Image,
                ContentKind::Sound,
                ContentKind::Prefab,
                ContentKind::Model,
                ContentKind::Data,
            ] {
                let on = content.only == Some(kind);
                let hint = format!("Only {}s, also from the folders inside this one", kind.label().to_lowercase());
                if theme::toggle(ui, on, kind.icon(), &hint).clicked() {
                    content.only = (!on).then_some(kind);
                }
            }
        });
    });
    ui.add_space(2.0);
    egui::SidePanel::left("content_folders")
        .default_width(230.0)
        .frame(egui::Frame::default().inner_margin(egui::Margin { right: 6, ..default() }))
        .show_inside(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                action = folder_tree(ui, content, "", 0).or(action.take());
                if content.show_classes {
                    action = classes_row(ui, content).or(action.take());
                }
            });
        });
    let frame = egui::Frame::default().inner_margin(egui::Margin { left: 8, ..default() });
    egui::CentralPanel::default().frame(frame).show_inside(ui, |ui| {
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            if content.folder == CLASSES_FOLDER {
                action = class_tiles(ui, content, pictures).or(action.take());
                return;
            }
            let search = content.search.trim().to_lowercase();
            let deep = !search.is_empty() || content.only.is_some();
            let shown = |path: &str| match deep {
                false => parent(path) == content.folder,
                true => {
                    let inside = content.folder.is_empty()
                        || after_move(path, &content.folder, "").is_some_and(|rest| !rest.is_empty());
                    inside && file_name(path).to_lowercase().contains(&search)
                }
            };
            let only = content.only;
            let folders: Vec<String> =
                content.folders.iter().filter(|f| only.is_none() && shown(f)).cloned().collect();
            let files: Vec<ContentEntry> = content
                .files
                .iter()
                .filter(|f| only.is_none_or(|only| only == f.kind) && shown(&f.path))
                .cloned()
                .collect();
            if folders.is_empty() && files.is_empty() {
                ui.add_space(24.0);
                ui.vertical_centered(|ui| {
                    ui.label(egui::RichText::new(if deep {
                        "Nothing found in this folder"
                    } else {
                        "This folder is empty.\nImport models, textures, sounds or videos into it, or save objects from the Scene panel as assets."
                    }).color(theme::TEXT_DIM));
                });
            }
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
                for (path, kind, data_kind) in folders
                    .iter()
                    .map(|f| (f, None, ""))
                    .chain(files.iter().map(|f| (&f.path, Some(f.kind), f.data_kind.as_str())))
                {
                    let selected = content.selected.as_ref() == Some(path);
                    let about = (kind == Some(ContentKind::Data)).then(|| about_data(path, data_kind));
                    let response = tile(ui, path, kind, content.tile, selected, pictures, (about.as_deref(), content.unsaved.contains(path)));
                    if response.clicked() || response.secondary_clicked() {
                        content.selected = Some(path.clone());
                    }
                    if std::mem::take(&mut content.scroll_to_selected) {
                        if selected { response.scroll_to_me(None) } else { content.scroll_to_selected = true }
                    }
                    action = handle(ui, content, &response, path, kind).or(action.take());
                    action = forced_menu(ui, content, &response, path, kind).or(action.take());
                    if response.double_clicked() {
                        action = match kind {
                            None => Some(Action::Show(path.clone())),
                            Some(ContentKind::Level) => Some(Action::OpenLevel(path.clone())),
                            Some(ContentKind::Sequence) => Some(Action::OpenSequence(path.clone())),
                            Some(ContentKind::Data | ContentKind::AnimationStates | ContentKind::Material | ContentKind::BlockGroup | ContentKind::ParticleSystem | ContentKind::DataTable | ContentKind::Curve | ContentKind::PhysicsMaterial) => Some(Action::Open(path.clone())),
                            Some(ContentKind::Model | ContentKind::Image | ContentKind::Sound) if ImportSettings::usual(path).is_some() => Some(Action::Open(path.clone())),
                            Some(kind) if kind.can_place() => Some(Action::Place(path.clone())),
                            _ => None,
                        };
                    }
                }
            });
            content.scroll_to_selected = false;
        });
    });
    focus_and_keys(ui, content, area, editing).or(action)
}

/// Clicking in it gives it the keys, clicking elsewhere (the level, the
/// Outliner) takes them away, as Unreal's panels. With them: Delete, F2 to
/// rename and Ctrl+D to duplicate what's chosen.
fn focus_and_keys(ui: &egui::Ui, content: &mut Content, area: egui::Rect, editing: bool) -> Option<Action> {
    let ctx = ui.ctx();
    let pressed = ctx.input(|i| i.pointer.any_pressed().then(|| i.pointer.interact_pos()).flatten());
    if let Some(at) = pressed {
        // Its own menus and windows float above it and don't count; in the
        // Content Drawer it floats itself, on its own layer.
        let floating = ctx
            .layer_id_at(at)
            .is_some_and(|layer| layer.order != egui::Order::Background && layer != ui.layer_id());
        if !floating {
            content.focused = area.contains(at);
        }
    }
    let busy = content.naming.is_some() || content.deleting.is_some() || ctx.wants_keyboard_input();
    if !content.focused || !editing || busy {
        return None;
    }
    let path = content.selected.clone()?;
    // A C++ class's files are the code editor's to rename or delete, as in Unreal.
    if class_in(&path).is_some() {
        return None;
    }
    // The person's keys for Delete, Duplicate and Rename (Preferences > Shortcuts).
    let keymap = crate::shortcuts::keymap(ctx);
    let key = |command| keymap.consume(crate::shortcuts::Command::Menu(command), ctx);
    if key(crate::menu::MenuCommand::Delete) {
        return Some(Action::Delete(path));
    }
    let is_file = content.files.iter().any(|f| f.path == path);
    if key(crate::menu::MenuCommand::Duplicate) && is_file {
        return Some(Action::Duplicate(path));
    }
    if key(crate::menu::MenuCommand::Rename) && !is_fixed(&path) {
        content.naming = Some((Some(path.clone()), file_name(&path).to_owned()));
    }
    None
}

/// `classes`: the C++ classes of the game's libraries (`cpp_classes::library_classes`).
pub fn content_browser(
    ui: &mut egui::Ui,
    state: &mut EditorState,
    commands: &mut Commands,
    (thumbs, images): (&mut Thumbnails, &Assets<Image>),
    editing: bool,
    classes: Vec<String>,
) {
    let root = assets_root();
    state.content.unsaved = state.data.unsaved_paths();
    let again = !state.content.scanned;
    if again {
        state.content.scan(&root);
    }
    state.content.classes.follow(classes, again);
    state.content.show_classes = state.cpp_build.has_cpp || !state.content.classes.entries.is_empty();
    let mut pictures = |path: &str, kind| thumbs.picture(path, kind, images);
    let Some(action) = panel(ui, &mut state.content, editing, &mut pictures) else {
        return;
    };
    let result = match action {
        Action::NewFolder(_)
        | Action::Delete(_)
        | Action::ConfirmDelete { .. }
        | Action::Duplicate(_)
        | Action::Move { .. }
        | Action::Place(_)
        | Action::PlaceAnimated(_)
        | Action::NewData { .. }
        | Action::NewStates(_)
        | Action::NewSequence(_)
        | Action::NewMaterial(_)
        | Action::NewBlockGroup(_)
        | Action::NewParticleSystem(_)
        | Action::NewCurve { .. }
        | Action::NewPhysicsMaterial(_)
        | Action::NewInstance(_)
        | Action::Import(_)
            if !editing =>
        {
            Err("Stop playing first".to_owned())
        }
        Action::Show(folder) => {
            state.content.show(&folder);
            return;
        }
        Action::AskFolder(folder) => {
            state.content.show(&folder);
            state.content.naming = Some((None, String::new()));
            return;
        }
        Action::NewFolder(path) => create_folder(&root, &path).map(|()| {
            state.content.show(parent(&path));
            format!("Created {path}")
        }),
        Action::Delete(path) => {
            commands.queue(move |world: &mut World| ask_delete(world, path));
            return;
        }
        Action::ConfirmDelete { path, replace_with } => {
            commands.queue(move |world: &mut World| delete_asset(world, &path, replace_with.as_deref()));
            return;
        }
        Action::NewData { folder, kind } => new_data_asset(&root, &folder, &kind).map(|path| {
            state.content.reveal(&path);
            state.content.naming = Some((Some(path.clone()), file_name(&path).to_owned()));
            format!("Created {path}")
        }),
        Action::NewStates(folder) => new_states_asset(&root, &folder).map(|path| {
            state.content.reveal(&path);
            state.content.naming = Some((Some(path.clone()), file_name(&path).to_owned()));
            format!("Created {path}")
        }),
        Action::NewSequence(folder) => new_sequence_asset(&root, &folder).map(|path| {
            state.content.reveal(&path);
            state.content.naming = Some((Some(path.clone()), file_name(&path).to_owned()));
            format!("Created {path}")
        }),
        Action::NewMaterial(folder) => new_material_asset(&root, &folder).map(|path| {
            state.content.reveal(&path);
            state.content.naming = Some((Some(path.clone()), file_name(&path).to_owned()));
            format!("Created {path}")
        }),
        Action::NewBlockGroup(folder) => new_block_group_asset(&root, &folder).map(|path| {
            state.content.reveal(&path);
            state.content.naming = Some((Some(path.clone()), file_name(&path).to_owned()));
            format!("Created {path}")
        }),
        Action::NewParticleSystem(folder) => crate::particle_tab::new_asset(&root, &folder).map(|path| {
            state.content.reveal(&path);
            state.content.naming = Some((Some(path.clone()), file_name(&path).to_owned()));
            format!("Created {path}")
        }),
        Action::NewCurve { folder, kind } => crate::curve_tab::new_asset(&root, &folder, kind).map(|path| {
            state.content.reveal(&path);
            state.content.naming = Some((Some(path.clone()), file_name(&path).to_owned()));
            format!("Created {path}")
        }),
        Action::NewPhysicsMaterial(folder) => crate::physics_material_tab::new_asset(&root, &folder).map(|path| {
            state.content.reveal(&path);
            state.content.naming = Some((Some(path.clone()), file_name(&path).to_owned()));
            format!("Created {path}")
        }),
        Action::NewInstance(parent) => new_instance_asset(&root, &parent).map(|path| {
            state.content.reveal(&path);
            state.content.naming = Some((Some(path.clone()), file_name(&path).to_owned()));
            format!("Created {path}, an instance of {}", shown_name(&parent, Some(ContentKind::Material)))
        }),
        Action::Open(path) => {
            commands.queue(move |world: &mut World| open_asset(world, &path));
            return;
        }
        Action::Import(folder) => {
            commands.queue(move |world: &mut World| crate::import::choose_files(world, &folder));
            return;
        }
        Action::Reimport(path) => {
            commands.queue(move |world: &mut World| crate::import::reimport_asset(world, &path));
            return;
        }
        Action::ImportSettings(path) => {
            commands.queue(move |world: &mut World| crate::import_settings::open(world, &path));
            return;
        }
        Action::Duplicate(path) => duplicate_on_disk(&root, &path, state.data.unsaved_texts().get(&path)).map(|copy| {
            let (of, to) = (path.clone(), copy.clone());
            commands.queue(move |world: &mut World| crate::import::follow_copy(world, &of, &to));
            state.content.reveal(&copy);
            // Named straight away, as in Unreal.
            if !is_fixed(&copy) {
                state.content.naming = Some((Some(copy.clone()), file_name(&copy).to_owned()));
            }
            format!("Duplicated {path} as {copy}")
        }),
        Action::ShowInExplorer(path) => show_in_explorer(&root, &path).map(|()| format!("Showing {path}")),
        Action::CopyFilePath(path) => {
            let full = disk_path(&root, &path);
            ui.ctx().copy_text(full.clone());
            state.toasts.info(format!("Copied {full}"));
            return;
        }
        Action::CopyText(text) => {
            ui.ctx().copy_text(text.clone());
            state.toasts.info(format!("Copied {text}"));
            return;
        }
        Action::OpenCode(files) => {
            let names: Vec<String> = files.iter().filter_map(|f| f.file_name()).map(|f| f.to_string_lossy().into_owned()).collect();
            let opened = crate::build_cpp::open_files_in_code_editor(&files);
            state.toasts.result(opened.map(|()| format!("Opening {} in {}", names.join(" and "), crate::build_cpp::code_editor_name())));
            return;
        }
        Action::NewCppClass => {
            commands.queue(|world: &mut World| crate::cpp_classes::open_new_class(world, None));
            return;
        }
        Action::ShowOnDisk(path) => show_on_disk(&path).map(|()| format!("Showing {}", path.display())),
        Action::Move { from, to } => {
            commands.queue(move |world: &mut World| move_in_editor(world, &assets_root(), &from, &to));
            return;
        }
        Action::Place(path) => {
            state.placing = Some(Placing { path, pixel: None, animated: false });
            return;
        }
        Action::PlaceAnimated(path) => {
            state.placing = Some(Placing { path, pixel: None, animated: true });
            return;
        }
        Action::Listen(path) => return listen_to_file(commands, &path),
        Action::OpenLevel(path) => {
            state.leaving = Some(Leaving::new(Leave::Open(root.join(path))));
            return;
        }
        Action::OpenSequence(path) => {
            commands.queue(move |world: &mut World| crate::timeline::open(world, &path));
            return;
        }
    };
    state.content.scanned = false;
    state.toasts.result(result);
}

/// New files can arrive while the window is in the background.
pub fn look_for_new_files(
    mut focus: EventReader<bevy::window::WindowFocused>,
    mut state: ResMut<EditorState>,
) {
    if focus.read().any(|event| event.focused) {
        state.content.scanned = false;
    }
}

// ---------------------------------------------------------------------------
// Into the level
// ---------------------------------------------------------------------------

/// What placing this file adds, around 0, 0, 0 on the floor.
fn objects_of(path: &str, animated: bool) -> Result<Vec<LevelObjectData>, String> {
    // A C++ class: an Empty with it, as Create > Custom Scripts adds one.
    if let Some(class) = class_in(path) {
        let mut object = LevelObjectData::new(class, Transform::IDENTITY, ObjectKind::Empty);
        object.actor = Some(nos_engine::actor::ActorData::new(class));
        return Ok(vec![object]);
    }
    let kind = kind_of(file_name(path));
    let one = |kind, height: f32| {
        let name = shown_name(path, Some(kind_of(file_name(path))));
        LevelObjectData::new(name, Transform::from_xyz(0.0, height, 0.0), kind)
    };
    Ok(match kind {
        ContentKind::Prefab => Prefab::load(&assets_root().join(path))?.objects,
        ContentKind::Model => {
            let model = ObjectKind::Model { path: path.to_owned(), animated, autoplay: None };
            let model = one(model, 0.0);
            vec![if animated { model.with_blob_shadow() } else { model.with_static() }]
        }
        ContentKind::Sound => vec![one(ObjectKind::Sound(SoundSource::ambient(path)), 1.0)],
        ContentKind::Video => vec![one(ObjectKind::Tv { video: Some(path.to_owned()), camera: None }, 0.0)],
        _ => return Err(format!("{} can't be placed in a level", file_name(path))),
    })
}

/// How far objects made around 0, 0, 0 have to move to be where the mouse
/// points. On a wall or ceiling the lowest one's middle goes there.
fn way_to(objects: &[LevelObjectData], point: Vec3, normal: Vec3) -> Vec3 {
    let on_floor = normal.y > 0.5;
    let places = nos_engine::level::places_together(objects);
    let lowest = places.iter().map(|place| place.translation.y).fold(f32::INFINITY, f32::min);
    let up = if on_floor { 0.0 } else { -lowest };
    point + Vec3::Y * up
}

/// What's being dragged into the viewport, shown where it would go.
#[derive(Component)]
pub struct Preview(String);

fn show_preview(world: &mut World, path: String, objects: Vec<LevelObjectData>, at: Vec3) {
    let root = world
        .spawn((Name::new("Preview"), Preview(path), EditorHidden, Transform::from_translation(at), Visibility::default()))
        .id();
    // Horror levels are dark; what's in your hand shouldn't be.
    let lamp = NosPointLight { intensity: 1.2, range: 4.0, mode: LightMobility::Dynamic, ..default() };
    world.spawn((lamp, Transform::from_xyz(0.0, 2.2, 0.0), Visibility::default(), ChildOf(root)));
    let places = nos_engine::level::places_together(&objects);
    for (mut object, place) in objects.into_iter().zip(places) {
        // Only its looks. It isn't part of the level yet, nor attached to anything there.
        object.static_geometry = false;
        (object.blob_shadow, object.physics, object.actor) = (None, None, None);
        (object.attach, object.transform) = (None, (&place).into());
        let id = spawn_object(world, &object);
        world.entity_mut(id).remove::<(LevelObject, ListOrder)>().insert(ChildOf(root));
    }
}

/// Puts what was dropped in the viewport on the surface under the mouse.
pub fn place_assets(
    mut state: ResMut<EditorState>,
    mut commands: Commands,
    mut ray_cast: MeshRayCast,
    target: Res<NosRenderTarget>,
    cameras: Query<(&Camera, &GlobalTransform), With<EditorCamera>>,
    ignore: Query<(), Or<(With<Effect>, With<EditorHidden>)>>,
    parents: Query<&ChildOf>,
    mut previews: Query<(Entity, &Preview, &mut Transform)>,
) {
    let dragged = state.dragged_in.take();
    for (entity, preview, _) in &previews {
        if state.placing.is_some() || dragged.as_ref().is_none_or(|d| d.path != preview.0) {
            commands.entity(entity).despawn();
        }
    }
    let is_preview = state.placing.is_none();
    let Some(placing) = state.placing.take().or(dragged) else { return };
    let pixel = placing.pixel.unwrap_or(target.size.as_vec2() / 2.0);
    let Ok((camera, at)) = cameras.single() else { return };
    let Ok(ray) = camera.viewport_to_world(at, pixel) else { return };
    let filter = |e: Entity| !ignore.contains(e) && !previews.contains(parents.root_ancestor(e));
    let settings = MeshRayCastSettings::default().with_filter(&filter);
    let hit = ray_cast.cast_ray(ray, &settings).first().map(|(e, hit)| (*e, hit.point, hit.normal));
    if kind_of(file_name(&placing.path)) == ContentKind::Image {
        let on = hit.map(|(entity, ..)| parents.root_ancestor(entity));
        let path = placing.path;
        commands.queue(move |world: &mut World| drop_texture(world, on, path, is_preview));
        return;
    }
    let mut objects = match objects_of(&placing.path, placing.animated) {
        Ok(objects) => objects,
        Err(e) => {
            if !is_preview {
                state.toasts.fail(e);
            }
            return;
        }
    };
    let hit = hit.map(|(_, point, normal)| (point, normal));
    let (point, normal) = hit.filter(|(point, _)| point.distance(ray.origin) < 60.0).unwrap_or_else(|| {
        // Nothing there: on the ground, not too far away.
        let reach = if ray.direction.y < -0.1 { -ray.origin.y / ray.direction.y } else { 5.0 };
        let point = ray.origin + ray.direction * reach.clamp(1.0, 15.0);
        (point.with_y(point.y.min(0.0)), Vec3::Y)
    });
    let way = way_to(&objects, point, normal);
    if is_preview {
        match previews.iter_mut().find(|(_, preview, _)| preview.0 == placing.path) {
            Some((.., mut transform)) => transform.translation = way,
            None => commands.queue(move |world: &mut World| show_preview(world, placing.path, objects, way)),
        }
        return;
    }
    let among: Vec<bool> = objects.iter().map(|o| nos_engine::level::attached_among(o, &objects)).collect();
    for (object, among) in objects.iter_mut().zip(among) {
        // One attached to another of them goes with that one.
        if !among {
            let at = Vec3::from_array(object.transform.translation) + way;
            object.transform.translation = at.to_array();
        }
    }
    let name = shown_name(&placing.path, Some(kind_of(file_name(&placing.path))));
    commands.queue(move |world: &mut World| add_objects(world, objects, &name));
}

/// A texture let go over an object, or only held over it (`is_preview`).
fn drop_texture(world: &mut World, on: Option<Entity>, path: String, is_preview: bool) {
    let name = file_name(&path).to_owned();
    let data = on.and_then(|on| Some((on, object_data(world.get_entity(on).ok()?)?)));
    let data = data.filter(|(_, data)| !data.locked).and_then(|(on, mut data)| {
        *texture_of(&mut data)? = Some(path.clone());
        Some((on, data))
    });
    let mut state = world.resource_mut::<EditorState>();
    let Some((on, data)) = data else {
        if !is_preview {
            state.toasts.fail(format!("Let go of {name} over a shape or model to put it on that"));
        }
        return;
    };
    if is_preview {
        return;
    }
    state.selected.set([on]);
    state.level_has_keys();
    apply_object(world, on, &data);
}

/// The texture of a shape, or the one a model gets instead of its own.
fn texture_of(data: &mut LevelObjectData) -> Option<&mut Option<String>> {
    match &mut data.kind {
        ObjectKind::Primitive { texture, .. } => Some(texture),
        ObjectKind::Model { .. } => Some(&mut data.look.texture),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    /// An assets folder of its own for each test.
    fn assets(test: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("nos_content_{test}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for dir in ["levels", "models", "Kitchen", "gltf"] {
            std::fs::create_dir_all(root.join(dir)).unwrap();
        }
        for file in ["models/sofa.glb", "models/sofa2.glb", "gltf/a.gltf", "gltf/a.png"] {
            std::fs::write(root.join(file), "x").unwrap();
        }
        let level = r#"a: "models/sofa.glb", b: "models/sofa2.glb", c: "other/models/sofa.glb""#;
        std::fs::write(root.join("levels/A.level.ron"), level).unwrap();
        root
    }

    fn level(root: &Path) -> String {
        std::fs::read_to_string(root.join("levels/A.level.ron")).unwrap()
    }

    /// All files corrected.
    fn corrected(files: usize) -> Result<Corrected, String> {
        Ok(Corrected { files, failed: Vec::new() })
    }

    fn read_only(file: &Path, on: bool) {
        let mut permissions = std::fs::metadata(file).unwrap().permissions();
        #[allow(clippy::permissions_set_readonly_false)]
        permissions.set_readonly(on);
        std::fs::set_permissions(file, permissions).unwrap();
    }

    #[test]
    fn a_file_that_cant_be_written_keeps_no_other_from_following() {
        let root = assets("read_only");
        let prefab = |name: &str, path: &str| {
            let model = ObjectKind::Model { path: path.into(), animated: false, autoplay: None };
            let file = root.join(name);
            Prefab::new(vec![LevelObjectData::new("Sofa", Transform::IDENTITY, model)]).save(&file).unwrap();
            file
        };
        // Files are corrected in the order of their names: the locked ones between others.
        let (first, locked) = (prefab("B.prefab.ron", "models/sofa.glb"), prefab("C.prefab.ron", "models/sofa.glb"));
        let (inside, last) = (prefab("models/D.prefab.ron", "models/sofa.glb"), prefab("z.prefab.ron", "models/sofa2.glb"));
        let before = std::fs::read_to_string(&locked).unwrap();
        [&locked, &inside].into_iter().for_each(|file| read_only(file, true));
        let mut world = World::new();
        world.init_resource::<EditorState>();
        world.resource_mut::<EditorState>().content.folder = "models".into();
        let kind = |path: &str| ObjectKind::Model { path: path.into(), animated: false, autoplay: None };
        let open = world.spawn(LevelObject(kind("models/sofa.glb"))).id();

        move_in_editor(&mut world, &root, "models", "Meshes");
        assert!(level(&root).contains("\"Meshes/sofa.glb\""));
        assert!(std::fs::read_to_string(&first).unwrap().contains("\"Meshes/sofa.glb\""));
        assert!(std::fs::read_to_string(&last).unwrap().contains("\"Meshes/sofa2.glb\""), "after the ones that failed");
        assert_eq!(std::fs::read_to_string(&locked).unwrap(), before, "whole, as it was");
        assert!(std::fs::read_to_string(root.join("Meshes/D.prefab.ron")).unwrap().contains("\"models/sofa.glb\""));
        assert!(!root.join("C.prefab.ron.new").exists(), "nothing left beside it");
        assert_eq!(world.get::<LevelObject>(open).unwrap().0, kind("Meshes/sofa.glb"), "the open level follows");
        let state = world.resource::<EditorState>();
        assert_eq!(state.content.folder, "Meshes");
        let toast = state.toasts.list().last().unwrap();
        assert_eq!((toast.kind, toast.text.as_str()), (ToastKind::Fail, "Moved models to Meshes (files corrected: 3)"));
        assert_eq!(toast.sub_text, "Couldn't be written, so still naming models: C.prefab.ron, Meshes/D.prefab.ron");
        let many: Vec<String> = (1..=7).map(|n| n.to_string()).collect();
        assert!(still_naming(&many, "a").ends_with(": 1, 2, 3, 4, 5 and 2 more"));

        // Replace and Delete: nothing deleted when a file can't be corrected.
        std::fs::write(root.join("models.glb"), "x").unwrap();
        std::fs::create_dir_all(root.join("models")).unwrap();
        std::fs::write(root.join("models/sofa.glb"), "x").unwrap();
        let refused = delete_on_disk(&root, "models/sofa.glb", Some("models.glb"), &default()).unwrap_err();
        assert!(refused.starts_with("Nothing deleted, can't correct ") && refused.contains("C.prefab.ron"), "{refused}");
        assert!(root.join("models/sofa.glb").exists());
        assert_eq!(std::fs::read_to_string(&locked).unwrap(), before);

        // Nothing moved: nothing follows.
        move_in_editor(&mut world, &root, "Nothing", "Something");
        let state = world.resource::<EditorState>();
        assert_eq!((state.content.folder.as_str(), state.toasts.list().last().unwrap().kind), ("Meshes", ToastKind::Fail));
        [&locked, &root.join("Meshes/D.prefab.ron")].into_iter().for_each(|file| read_only(file, false));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn names_with_an_apostrophe_or_accents_follow_what_moves() {
        let root = assets("apostrophe");
        // "e" and an accent mark of its own, as some programs name files.
        let names = ["models/Kid's Bed.glb", "models/Cafe\u{301}.glb"];
        let model = |path: &str| {
            let kind = ObjectKind::Model { path: path.into(), animated: false, autoplay: None };
            LevelObjectData::new("Bed", Transform::IDENTITY, kind)
        };
        let prefab = root.join("Beds.prefab.ron");
        Prefab::new(names.map(model).to_vec()).save(&prefab).unwrap();
        let written = std::fs::read_to_string(&prefab).unwrap();
        assert!(written.contains(r"Kid\'s Bed") && written.contains(r"Cafe\u{301}"), "as ron writes them: {written}");
        for name in names {
            std::fs::write(root.join(name), "x").unwrap();
            assert_eq!(references::referencers_on_disk(&root, name, &default()), [("Beds.prefab.ron".to_owned(), 1)]);
        }
        let paths = |root: &Path| {
            let mut prefab = Prefab::load(&root.join("Beds.prefab.ron")).unwrap();
            prefab.objects.iter_mut().map(|o| o.kind.asset_path_mut().unwrap().clone()).collect::<Vec<_>>()
        };
        // The folder: what comes after it is written as before.
        assert_eq!(move_asset(&root, "models", "Beds", &default()), corrected(2));
        assert_eq!(std::fs::read_to_string(&prefab).unwrap(), written.replace("models/", "Beds/"));
        assert_eq!(move_asset(&root, "Beds", "models", &default()), corrected(2));
        assert_eq!(std::fs::read_to_string(&prefab).unwrap(), written);
        // The file itself, and replaced by the other, written as ron does.
        assert_eq!(move_asset(&root, names[0], "models/Bed.glb", &default()), corrected(1));
        assert_eq!(delete_on_disk(&root, "models/Bed.glb", Some(names[1]), &default()), Ok(1));
        assert_eq!(paths(&root), [names[1], names[1]]);
        assert_eq!(std::fs::read_to_string(&prefab).unwrap(), written.replace(r"Kid\'s Bed", r"Cafe\u{301}"));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn moving_corrects_levels() {
        let root = assets("move");
        create_folder(&root, "Kitchen/Kitchen Furniture").unwrap();
        let to = "Kitchen/Kitchen Furniture/sofa.glb";
        assert_eq!(move_asset(&root, "models/sofa.glb", to, &default()), corrected(1));
        assert!(root.join(to).exists() && !root.join("models/sofa.glb").exists());
        let expected = r#"a: "Kitchen/Kitchen Furniture/sofa.glb", b: "models/sofa2.glb", c: "other/models/sofa.glb""#;
        assert_eq!(level(&root), expected);
        // A whole folder.
        assert_eq!(move_asset(&root, "Kitchen", "Cooking", &default()), corrected(1));
        assert!(level(&root).contains(r#""Cooking/Kitchen Furniture/sofa.glb""#));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn refuses_what_would_break() {
        let root = assets("refuse");
        let before = level(&root);
        for (from, to) in [
            ("models/sofa.glb", "models/sofa2.glb"),   // exists
            ("models", "models/models"),               // into itself
            ("levels/A.level.ron", "A.level.ron"),     // fixed place
            ("models/sofa.glb", "levels/sofa.glb"),    // fixed place
            ("gltf/a.png", "Kitchen/a.png"),           // used by the .gltf beside it
            ("models/sofa.glb", "models/so\"fa.glb"),  // name
            ("models/missing.glb", "Kitchen/missing.glb"),
        ] {
            assert!(move_asset(&root, from, to, &default()).is_err(), "{from} to {to}");
        }
        assert_eq!(level(&root), before);
        assert!(move_asset(&root, "gltf", "Kitchen/gltf", &default()).is_ok());
        create_folder(&root, "New").unwrap();
        assert!(create_folder(&root, "New").is_err(), "exists");
        std::fs::remove_dir_all(root).unwrap();
    }

    /// An asset's import settings go where it goes, and aren't an asset of their own.
    #[test]
    fn import_settings_follow_their_asset() {
        let root = assets("settings");
        let settings = |path: &str| std::fs::read_to_string(settings_file(&root.join(path))).ok();
        std::fs::write(settings_file(&root.join("models/sofa.glb")), "(scale: 2.0)").unwrap();
        std::fs::write(settings_file(&root.join("models/lost.glb")), "(scale: 3.0)").unwrap();
        let listed = || {
            let mut content = Content::default();
            content.scan(&root);
            content.files.iter().filter(|f| f.path.contains("import")).map(|f| f.path.clone()).collect::<Vec<_>>()
        };
        assert_eq!(listed(), ["models/lost.glb.import.ron"], "only one without its asset, to be deleted");

        let copy = duplicate_on_disk(&root, "models/sofa.glb", None).unwrap();
        assert_eq!((copy.as_str(), settings(&copy).as_deref()), ("models/sofa3.glb", Some("(scale: 2.0)")));
        move_asset(&root, "models/sofa.glb", "Kitchen/chair.glb", &default()).unwrap();
        assert_eq!((settings("models/sofa.glb"), settings("Kitchen/chair.glb").as_deref()), (None, Some("(scale: 2.0)")));
        // Another's, left behind there, isn't taken for its own, nor lost.
        assert!(move_asset(&root, "models/sofa2.glb", "models/lost.glb", &default()).unwrap_err().contains("delete that file first"));
        assert!(root.join("models/sofa2.glb").is_file());
        move_asset(&root, "Kitchen", "Hall", &default()).unwrap();
        assert!(settings("Hall/chair.glb").is_some(), "with its folder");
        delete_on_disk(&root, "Hall/chair.glb", None, &default()).unwrap();
        assert_eq!(std::fs::read_dir(root.join("Hall")).unwrap().count(), 0);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_levels_lightmaps_and_navigation_mesh_go_with_it_and_are_its_own() {
        let root = assets("lightmaps");
        std::fs::write(root.join("levels/A.lightmaps"), "baked").unwrap();
        std::fs::write(root.join("levels/A.navmesh"), "built").unwrap();
        // Listed as the level's, as an asset's import settings are; one without its level shows.
        let mut content = Content::default();
        std::fs::write(root.join("levels/Gone.lightmaps"), "left").unwrap();
        std::fs::write(root.join("levels/Gone.navmesh"), "left").unwrap();
        content.scan(&root);
        let mut listed: Vec<&str> = content.files.iter().map(|f| f.path.as_str()).filter(|p| p.starts_with("levels/")).collect();
        listed.sort();
        assert_eq!(listed, ["levels/A.level.ron", "levels/Gone.lightmaps", "levels/Gone.navmesh"]);
        // Duplicated with it, and its copy's name not taken by one of another (A2's
        // lightmaps, A3's navigation mesh).
        std::fs::write(root.join("levels/A2.lightmaps"), "another's").unwrap();
        std::fs::write(root.join("levels/A3.navmesh"), "another's").unwrap();
        let copy = duplicate_on_disk(&root, "levels/A.level.ron", None).unwrap();
        assert_eq!(copy, "levels/A4.level.ron");
        assert_eq!(std::fs::read_to_string(root.join("levels/A4.lightmaps")).unwrap(), "baked");
        assert_eq!(std::fs::read_to_string(root.join("levels/A4.navmesh")).unwrap(), "built");
        // Deleted with it.
        delete_on_disk(&root, "levels/A4.level.ron", None, &default()).unwrap();
        assert!(!root.join("levels/A4.lightmaps").exists() && !root.join("levels/A4.navmesh").exists());
        assert!(root.join("levels/A.lightmaps").is_file() && root.join("levels/A.navmesh").is_file());
        // Only a level's: a model's files of that name stay.
        std::fs::write(root.join("models/sofa.lightmaps"), "not a level's").unwrap();
        std::fs::write(root.join("models/sofa.navmesh"), "not a level's").unwrap();
        delete_on_disk(&root, "models/sofa.glb", None, &default()).unwrap();
        assert!(root.join("models/sofa.lightmaps").is_file() && root.join("models/sofa.navmesh").is_file());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn delete_with_force_or_replace_references() {
        let root = assets("delete");
        let users = references::referencers_on_disk(&root, "models/sofa.glb", &default());
        assert_eq!(users, [("levels/A.level.ron".to_owned(), 1)]);
        assert_eq!(references::referencers_on_disk(&root, "models", &default()).len(), 1, "what's in a folder");
        assert!(references::referencers_on_disk(&root, "Kitchen", &default()).is_empty());

        // Refused, and nothing changes.
        let before = level(&root);
        for (path, replace_with) in [
            ("", None),
            ("levels", None),
            ("models/missing.glb", None),
            ("models", Some("models/sofa2.glb")),         // a folder can't be replaced
            ("models/sofa.glb", Some("models/other.glb")), // not there
            ("models/sofa.glb", Some("models/sofa.glb")),
        ] {
            assert!(delete_on_disk(&root, path, replace_with, &default()).is_err(), "{path} {replace_with:?}");
        }
        assert_eq!(level(&root), before);
        assert!(root.join("models/sofa.glb").exists());

        // Replace and Delete: what used it uses the other one.
        assert_eq!(delete_on_disk(&root, "models/sofa.glb", Some("models/sofa2.glb"), &default()), Ok(1));
        assert!(!root.join("models/sofa.glb").exists());
        let expected = r#"a: "models/sofa2.glb", b: "models/sofa2.glb", c: "other/models/sofa.glb""#;
        assert_eq!(level(&root), expected);
        // Delete Anyway: what used it is left as it was.
        assert_eq!(delete_on_disk(&root, "models/sofa2.glb", None, &default()), Ok(0));
        assert_eq!(level(&root), expected);
        // A folder with all in it.
        assert_eq!(delete_on_disk(&root, "gltf", None, &default()), Ok(0));
        assert!(!root.join("gltf").exists());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn duplicate_names_the_copy_as_unreal() {
        assert_eq!(split_ending("sofa.glb"), ("sofa", ".glb"));
        assert_eq!(split_ending("Hall.prefab.ron"), ("Hall", ".prefab.ron"));
        assert_eq!(split_ending("Tape.data.ron"), ("Tape", ".data.ron"), "renamed, it stays a data asset");
        assert_eq!(split_ending("A.level.ron"), ("A", ".level.ron"));
        assert_eq!(split_ending("README"), ("README", ""));
        let free = |_: &str| false;
        assert_eq!(copy_name("models/sofa.glb", free), "models/sofa2.glb");
        assert_eq!(copy_name("bed9.png", free), "bed10.png");
        assert_eq!(copy_name("Hall.prefab.ron", free), "Hall2.prefab.ron");
        assert_eq!(copy_name("a.png", |p| ["a2.png", "a3.png"].contains(&p)), "a4.png");

        let root = assets("duplicate");
        assert_eq!(duplicate_on_disk(&root, "models/sofa.glb", None), Ok("models/sofa3.glb".to_owned()));
        assert_eq!(std::fs::read_to_string(root.join("models/sofa3.glb")).unwrap(), "x");
        assert_eq!(duplicate_on_disk(&root, "levels/A.level.ron", None), Ok("levels/A2.level.ron".to_owned()));
        assert_eq!(std::fs::read_to_string(root.join("levels/A2.level.ron")).unwrap(), level(&root));
        assert!(duplicate_on_disk(&root, "models", None).is_err(), "not a folder");
        assert!(duplicate_on_disk(&root, "models/missing.glb", None).is_err());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn open_level_follows_a_move() {
        let mut world = World::new();
        let kind = |path: &str| ObjectKind::Tv { video: Some(path.into()), camera: None };
        let moved = world.spawn(LevelObject(kind("videos/a.mp4"))).id();
        let other = world.spawn(LevelObject(kind("videos2/a.mp4"))).id();
        follow_move(&mut world, "videos", "Living Room/Tapes");
        assert_eq!(world.get::<LevelObject>(moved).unwrap().0, kind("Living Room/Tapes/a.mp4"));
        assert_eq!(world.get::<LevelObject>(other).unwrap().0, kind("videos2/a.mp4"));

        // Sounds: placed, underfoot and in the fields of a class.
        let mut actor = ActorData::new("Door");
        actor.set("open_sound", "\"Sounds/Open\"").unwrap();
        let object = world
            .spawn((
                LevelObject(ObjectKind::Empty),
                SoundSource::ambient("Sounds/a.wav"),
                Footsteps("Sounds/Wood".into()),
                actor,
            ))
            .id();
        follow_move(&mut world, "Sounds", "Shared/Audio");
        assert_eq!(world.get::<SoundSource>(object).unwrap().sound, "Shared/Audio/a.wav");
        assert_eq!(world.get::<Footsteps>(object).unwrap().0, "Shared/Audio/Wood");
        let mut actor = world.get_mut::<ActorData>(object).unwrap();
        assert_eq!(actor.texts_mut().next().unwrap(), "Shared/Audio/Open");

        // Post Process Materials' shaders, on a Camera and a Post Process Volume.
        let effect = |shader: &str| ScreenEffect { shader: shader.into(), ..default() };
        let camera = |shader: &str| ObjectKind::Camera(SecurityCamera { effects: vec![effect(shader)], ..default() });
        let volume = |shader: &str| ObjectKind::PostProcessVolume(PostProcessVolume { effects: vec![effect(shader)], ..default() });
        let (cam, vol) = (world.spawn(LevelObject(camera("Shaders/Tape.wgsl"))).id(), world.spawn(LevelObject(volume("Shaders/Grey.wgsl"))).id());
        follow_move(&mut world, "Shaders", "Looks");
        assert_eq!(world.get::<LevelObject>(cam).unwrap().0, camera("Looks/Tape.wgsl"));
        assert_eq!(world.get::<LevelObject>(vol).unwrap().0, volume("Looks/Grey.wgsl"));
    }

    /// Draws the panel; returns what the user did and where each text is.
    fn frame(
        ctx: &egui::Context,
        content: &mut Content,
        events: Vec<egui::Event>,
    ) -> (Option<Action>, Vec<(String, egui::Pos2)>) {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1200.0, 400.0))),
            events,
            ..Default::default()
        };
        let mut action = None;
        let output = ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let mut pictures = |_: &str, kind: ContentKind| Picture::Icon(kind.icon(), kind.color());
                action = panel(ui, content, true, &mut pictures).or(action.take());
            });
        });
        let texts = output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Text(t) => {
                    let middle = t.pos + t.galley.size() / 2.0;
                    Some((t.galley.text().to_owned(), middle))
                }
                _ => None,
            })
            .collect();
        (action, texts)
    }

    #[test]
    fn a_shader_file_is_a_shader() {
        assert_eq!(kind_of("Shaders/VHS.wgsl"), ContentKind::Shader);
        assert_eq!(kind_of("Shaders/VHS.WGSL"), ContentKind::Shader);
        assert_eq!(ContentKind::Shader.label(), "Shader");
        assert_eq!(kind_of("Shaders/notes.txt"), ContentKind::Other);
        assert_eq!(kind_of("Meshes/Lost.glb.import.ron"), ContentKind::Other, "not a sequence");
    }

    /// A particle system is a kind of its own, shown without its ending, and the
    /// pictures it names are corrected when they move.
    #[test]
    fn a_particle_system_is_its_own_kind_and_follows_what_it_names() {
        assert_eq!(kind_of("Particles/Tube Sparks.particles.ron"), ContentKind::ParticleSystem);
        assert_eq!(kind_of("Particles/TUBE.PARTICLES.RON"), ContentKind::ParticleSystem);
        assert_eq!(shown_name("Particles/Tube Sparks.particles.ron", Some(ContentKind::ParticleSystem)), "Tube Sparks");
        assert_eq!(split_ending("Tube Sparks.particles.ron"), ("Tube Sparks", ".particles.ron"));
        assert_eq!(ContentKind::ParticleSystem.label(), "Particle System");
        assert!(crate::references::can_refer("Particles/Tube Sparks.particles.ron"));
        let root = assets("particles");
        let system = nos_engine::particles::ParticleSystem {
            emitters: vec![nos_engine::particles::Emitter { particles: Particles { texture: Some("models/sofa2.glb".into()), ..default() }, ..default() }],
            ..default()
        };
        std::fs::write(root.join("Kitchen/Sparks.particles.ron"), system.to_text()).unwrap();
        assert_eq!(move_asset(&root, "models/sofa2.glb", "Kitchen/spark.png", &default()), corrected(2));
        let moved = nos_engine::particles::ParticleSystem::from_text(&std::fs::read_to_string(root.join("Kitchen/Sparks.particles.ron")).unwrap()).unwrap();
        assert_eq!(moved.emitters[0].particles.texture.as_deref(), Some("Kitchen/spark.png"));
        std::fs::remove_dir_all(root).unwrap();
    }

    /// A curve is a kind of its own, shown without its ending; a level naming one is
    /// corrected when it moves, and its keys' names (Linear, Hold) are never paths.
    #[test]
    fn a_curve_is_its_own_kind_and_what_names_it_follows_it() {
        assert_eq!(kind_of("Data/Flicker.curve.ron"), ContentKind::Curve);
        assert_eq!(kind_of("Data/FLICKER.CURVE.RON"), ContentKind::Curve);
        assert_eq!(shown_name("Data/Flicker.curve.ron", Some(ContentKind::Curve)), "Flicker");
        assert_eq!(split_ending("Flicker.curve.ron"), ("Flicker", ".curve.ron"));
        assert_eq!(ContentKind::Curve.label(), "Curve");
        let root = assets("curve");
        let curve = nos_engine::curve::Curve::number(&[(0.0, 1.0), (1.0, 0.0)], nos_engine::curve::CurveInterpolation::Linear);
        curve.save(&root.join("Kitchen/Flicker.curve.ron")).unwrap();
        std::fs::write(root.join("levels/A.level.ron"), r#"fields: {"switch_on": "Kitchen/Flicker.curve.ron"}"#).unwrap();
        assert_eq!(move_asset(&root, "Kitchen/Flicker.curve.ron", "models/Lamp.curve.ron", &default()), corrected(1));
        assert_eq!(level(&root), r#"fields: {"switch_on": "models/Lamp.curve.ron"}"#);
        assert_eq!(nos_engine::curve::Curve::load(&root.join("models/Lamp.curve.ron")).unwrap(), curve, "as it was");
        std::fs::remove_dir_all(root).unwrap();
    }

    /// A data table is a kind of its own, shown without its ending, and the files its
    /// rows name are corrected when they move; its rows' kind and names aren't paths.
    #[test]
    fn a_data_table_is_its_own_kind_and_follows_what_its_rows_name() {
        assert_eq!(kind_of("Data/Enemies.table.ron"), ContentKind::DataTable);
        assert_eq!(kind_of("Data/ENEMIES.TABLE.RON"), ContentKind::DataTable);
        assert_eq!(shown_name("Data/Enemies.table.ron", Some(ContentKind::DataTable)), "Enemies");
        assert_eq!(split_ending("Enemies.table.ron"), ("Enemies", ".table.ron"));
        assert_eq!(ContentKind::DataTable.label(), "Data Table");
        assert!(crate::references::can_refer("Data/Enemies.table.ron"));
        let root = assets("table");
        let mut table = nos_engine::actor::DataTable::new("models/sofa2.glb");
        for name in ["models/sofa2.glb", "Other"] {
            let mut row = nos_engine::actor::TableRow { name: name.into(), ..default() };
            row.fields.insert("picture".into(), ron::Value::String("models/sofa2.glb".into()));
            table.rows.push(row);
        }
        table.save(&root.join("Kitchen/Things.table.ron")).unwrap();
        assert_eq!(move_asset(&root, "models/sofa2.glb", "Kitchen/spark.png", &default()), corrected(2));
        let moved = nos_engine::actor::DataTable::load(&root.join("Kitchen/Things.table.ron")).unwrap();
        assert_eq!(moved.kind, "models/sofa2.glb", "a kind, not a path");
        let names: Vec<&str> = moved.rows.iter().map(|row| row.name.as_str()).collect();
        assert_eq!(names, ["models/sofa2.glb", "Other"], "names, not paths");
        assert!(moved.rows.iter().all(|row| row.fields["picture"] == ron::Value::String("Kitchen/spark.png".into())));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn moving_corrects_prefabs_even_inside_what_moves() {
        let root = assets("prefab");
        let model = ObjectKind::Model { path: "models/sofa.glb".into(), animated: false, autoplay: None };
        let sofa = LevelObjectData::new("Sofa", Transform::from_xyz(4.0, 0.5, 2.0), model);
        let prefab = Prefab::new(vec![sofa]);
        assert_eq!(prefab.objects[0].transform.translation, [0.0, 0.5, 0.0]);
        prefab.save(&root.join("models/Sofa.prefab.ron")).unwrap();
        assert_eq!(kind_of("Sofa.prefab.ron"), ContentKind::Prefab);

        assert_eq!(move_asset(&root, "models", "Meshes", &default()), corrected(2));
        let mut moved = Prefab::load(&root.join("Meshes/Sofa.prefab.ron")).unwrap();
        assert_eq!(moved.objects[0].kind.asset_path_mut().unwrap(), "Meshes/sofa.glb");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn data_assets_are_listed_with_their_kind_and_follow_what_moves() {
        let root = assets("data");
        let mut tape = DataAsset::new("Item");
        tape.set("model", r#""models/sofa.glb""#).unwrap();
        tape.set("gone_field", "3").unwrap();
        tape.save(&root.join("Items/Tape.data.ron")).unwrap();
        let mut shelf = DataAsset::new("Shelf");
        shelf.set("items", r#"["Items/Tape.data.ron"]"#).unwrap();
        shelf.save(&root.join("Items/Shelf.data.ron")).unwrap();
        std::fs::write(root.join("Items/Broken.data.ron"), "(kind").unwrap();
        let mut content = Content::default();
        content.scan(&root);
        let listed: Vec<_> = content.data_assets();
        let listed: Vec<_> = listed.iter().map(|(path, kind)| (path.as_str(), kind.as_str())).collect();
        assert_eq!(listed, [("Items/Broken.data.ron", ""), ("Items/Shelf.data.ron", "Shelf"), ("Items/Tape.data.ron", "Item")]);
        assert_eq!(kind_of("Tape.data.ron"), ContentKind::Data, "not a sequence");
        assert_eq!(shown_name("Items/Tape.data.ron", Some(ContentKind::Data)), "Tape");
        assert_eq!(about_data("a.data.ron", "Item"), "Data File (Item) · a.data.ron");

        // The model it names moved, then it was renamed itself: the paths follow,
        // and what the game no longer knows stays in the file.
        let uses = references::referencers_on_disk(&root, "models/sofa.glb", &default());
        assert!(uses.contains(&("Items/Tape.data.ron".into(), 1)), "{uses:?}");
        move_asset(&root, "models", "Meshes", &default()).unwrap();
        move_asset(&root, "Items/Tape.data.ron", "Items/Video Tape.data.ron", &default()).unwrap();
        tape.set("model", r#""Meshes/sofa.glb""#).unwrap();
        assert_eq!(DataAsset::load(&root.join("Items/Video Tape.data.ron")), Ok(tape));
        assert_eq!(DataAsset::load(&root.join("Items/Shelf.data.ron")).unwrap().texts_mut().next().unwrap(), "Items/Video Tape.data.ron");

        // A folder called as the kind, then one as a field: only paths follow.
        let before = std::fs::read_to_string(root.join("Items/Video Tape.data.ron")).unwrap();
        move_asset(&root, "Items", "Item", &default()).unwrap();
        assert_eq!(std::fs::read_to_string(root.join("Item/Video Tape.data.ron")).unwrap(), before);
        move_asset(&root, "Item", "model", &default()).unwrap();
        move_asset(&root, "model", "Things", &default()).unwrap();
        assert_eq!(std::fs::read_to_string(root.join("Things/Video Tape.data.ron")).unwrap(), before);
        let shelf = std::fs::read_to_string(root.join("Things/Shelf.data.ron")).unwrap();
        assert!(shelf.contains("\"Things/Video Tape.data.ron\""), "{shelf}");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn placed_where_the_mouse_points() {
        let lamp = |y| LevelObjectData::new("Lamp", Transform::from_xyz(0.0, y, 0.0), ObjectKind::Empty);
        let objects = [lamp(2.5), lamp(2.0)];
        let on_floor = Vec3::new(1.0, 0.2, 3.0);
        assert_eq!(way_to(&objects, on_floor, Vec3::Y), on_floor);
        // The lowest one goes exactly there.
        let on_wall = way_to(&objects, Vec3::new(1.0, 1.5, 3.0), Vec3::X);
        assert_eq!(on_wall, Vec3::new(1.0, -0.5, 3.0));
    }

    #[test]
    fn click_and_drag_in_the_panel() {
        let root = assets("panel");
        let mut content = Content::default();
        content.scan(&root);
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: default(),
        };
        let mut texts = Vec::new();
        for _ in 0..3 {
            texts = frame(&ctx, &mut content, vec![]).1;
        }
        // The first one is in the tree.
        let find = |texts: &[(String, egui::Pos2)], text: &str| {
            texts.iter().find(|(t, _)| t == text).unwrap_or_else(|| panic!("{text} in {texts:?}")).1
        };

        let models = find(&texts, "Models");
        frame(&ctx, &mut content, vec![egui::Event::PointerMoved(models)]);
        frame(&ctx, &mut content, vec![button(models, true)]);
        let (action, _) = frame(&ctx, &mut content, vec![button(models, false)]);
        assert_eq!(action, Some(Action::Show("models".into())));

        content.folder = "models".into();
        let (_, texts) = frame(&ctx, &mut content, vec![]);
        let (sofa, kitchen) = (find(&texts, "Sofa"), find(&texts, "Kitchen"));
        frame(&ctx, &mut content, vec![egui::Event::PointerMoved(sofa)]);
        frame(&ctx, &mut content, vec![button(sofa, true)]);
        for step in [0.3, 0.7, 1.0] {
            let at = sofa.lerp(kitchen, step);
            frame(&ctx, &mut content, vec![egui::Event::PointerMoved(at)]);
        }
        let (action, _) = frame(&ctx, &mut content, vec![button(kitchen, false)]);
        let expected = Action::Move { from: "models/sofa.glb".into(), to: "Kitchen/sofa.glb".into() };
        assert_eq!(action, Some(expected));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn new_makes_a_data_asset_of_a_chosen_kind_and_its_name_is_typed_next() {
        let root = assets("new data");
        let path = new_data_asset(&root, "models", "Item").unwrap();
        assert_eq!(path, "models/New Item.data.ron");
        assert_eq!(new_data_asset(&root, "models", "Item").unwrap(), "models/New Item2.data.ron", "a name that's free");
        assert_eq!(DataAsset::load(&root.join(&path)), Ok(DataAsset::new("Item")));
        assert!(new_data_asset(&root, "levels", "Item").is_err());
        // A copy has the changes not saved yet.
        let edited = "(kind: \"Item\", fields: {\"name\": \"Key\"})".to_owned();
        let copy = duplicate_on_disk(&root, &path, Some(&edited)).unwrap();
        assert_eq!(std::fs::read_to_string(root.join(&copy)).unwrap(), edited);
        std::fs::remove_file(root.join(&copy)).unwrap();

        let mut content = Content::default();
        content.scan(&root);
        content.folder = "models".into();
        content.unsaved = [path.clone()].into();
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let find = |texts: &[(String, egui::Pos2)], text: &str| {
            texts.iter().rev().find(|(t, _)| t.contains(text)).unwrap_or_else(|| panic!("{text} in {texts:?}")).1
        };
        let press = |content: &mut Content, at: egui::Pos2| {
            let button = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: default() };
            frame(&ctx, content, vec![egui::Event::PointerMoved(at)]);
            frame(&ctx, content, vec![]); // a tooltip's first frame is over the button
            frame(&ctx, content, vec![button(true)]);
            let (action, _) = frame(&ctx, content, vec![button(false)]);
            (action, (0..3).map(|_| frame(&ctx, content, vec![]).1).last().unwrap())
        };
        let texts = (0..3).map(|_| frame(&ctx, &mut content, vec![]).1).last().unwrap();
        find(&texts, "New Item*");
        let new = find(&texts, &format!("{}  New", icons::PLUS));

        // A game without kinds is told how to have one.
        let (_, texts) = press(&mut content, new);
        let (_, texts) = press(&mut content, find(&texts, "Data File"));
        find(&texts, "no kinds of data yet");
        find(&texts, "NOS_DATA(MyData)");
        press(&mut content, egui::pos2(1100.0, 390.0));
        // Chosen out of the game's.
        content.data_kinds = vec!["Item".into(), "Key".into()];
        let (_, texts) = press(&mut content, new);
        let (_, texts) = press(&mut content, find(&texts, "Data File"));
        let (action, _) = press(&mut content, find(&texts, "Key"));
        assert_eq!(action, Some(Action::NewData { folder: "models".into(), kind: "Key".into() }));

        // Typing takes the name's place, not its ending's.
        content.naming = Some((Some(path.clone()), file_name(&path).to_owned()));
        frame(&ctx, &mut content, vec![]);
        frame(&ctx, &mut content, vec![]);
        frame(&ctx, &mut content, vec![egui::Event::Text("Cellar Key".into())]);
        let (action, _) = frame(&ctx, &mut content, vec![key(egui::Key::Enter, default())]);
        assert_eq!(action, Some(Action::Move { from: path.clone(), to: "models/Cellar Key.data.ron".into() }));

        // What's dragged says which kind of data it is.
        assert_eq!(content.what_is(&path, Some(ContentKind::Data)), "Item");
        assert_eq!(content.what_is("models", None), "Folder");
        std::fs::remove_dir_all(root).unwrap();
    }

    fn key(key: egui::Key, modifiers: egui::Modifiers) -> egui::Event {
        egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }
    }

    #[test]
    fn keys_once_clicked() {
        let root = assets("keys");
        let mut content = Content::default();
        content.scan(&root);
        content.folder = "models".into();
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let texts = (0..3).map(|_| frame(&ctx, &mut content, vec![]).1).last().unwrap();
        let sofa = texts.iter().find(|(t, _)| t == "Sofa").unwrap().1;
        let none = egui::Modifiers::NONE;

        // Not clicked yet: the keys are the level's.
        content.selected = Some("models/sofa.glb".into());
        assert_eq!(frame(&ctx, &mut content, vec![key(egui::Key::Delete, none)]).0, None);
        assert!(!content.has_keys());

        let click = |pressed| egui::Event::PointerButton {
            pos: sofa,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: none,
        };
        frame(&ctx, &mut content, vec![egui::Event::PointerMoved(sofa)]);
        frame(&ctx, &mut content, vec![click(true)]);
        frame(&ctx, &mut content, vec![click(false)]);
        assert!(content.has_keys());
        let sofa = || "models/sofa.glb".to_owned();
        let (action, _) = frame(&ctx, &mut content, vec![key(egui::Key::Delete, none)]);
        assert_eq!(action, Some(Action::Delete(sofa())));
        let (action, _) = frame(&ctx, &mut content, vec![key(egui::Key::D, egui::Modifiers::COMMAND)]);
        assert_eq!(action, Some(Action::Duplicate(sofa())));
        frame(&ctx, &mut content, vec![key(egui::Key::F2, none)]);
        assert_eq!(content.naming, Some((Some(sofa()), "sofa.glb".to_owned())));
        content.naming = None;
        content.lose_keys();
        assert_eq!(frame(&ctx, &mut content, vec![key(egui::Key::Delete, none)]).0, None);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn right_click_menus_shown_for_screenshots() {
        let root = assets("menu");
        let mut content = Content::default();
        content.scan(&root);
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let has = |texts: &[(String, egui::Pos2)], label: &str| texts.iter().any(|(t, _)| t.ends_with(label));

        content.show("models");
        content.open_menu("models/sofa.glb");
        let texts = (0..3).map(|_| frame(&ctx, &mut content, vec![]).1).last().unwrap();
        for label in ["USE", "Place in the level", "Place animated", "EDIT", "Import Settings", "Reimport", "Rename", "Duplicate", "Delete", "ON DISK", "Show in Folder", "Copy Path", "FIND", "Where It's Used...", "Sizes..."] {
            assert!(has(&texts, label), "{label} in the file's menu: {texts:?}");
        }
        assert!(!has(&texts, "New Folder"));
        assert!(has(&texts, "Open"), "a model opens in its tab");

        // A texture opens in its tab too.
        content.show("gltf");
        content.open_menu("gltf/a.png");
        let texts = (0..3).map(|_| frame(&ctx, &mut content, vec![]).1).last().unwrap();
        for label in ["EDIT", "Open", "Import Settings", "Reimport"] {
            assert!(has(&texts, label), "{label} in a texture's menu: {texts:?}");
        }
        // And a sound, which it still can be listened to from.
        std::fs::write(root.join("gltf/hum.wav"), "x").unwrap();
        content.scan(&root);
        content.show("gltf");
        content.open_menu("gltf/hum.wav");
        let texts = (0..3).map(|_| frame(&ctx, &mut content, vec![]).1).last().unwrap();
        for label in ["USE", "Listen", "EDIT", "Open", "Import Settings", "Reimport"] {
            assert!(has(&texts, label), "{label} in a sound's menu: {texts:?}");
        }
        // A data table opens in its tab, and is reimported from its CSV.
        std::fs::write(root.join("gltf/Enemies.table.ron"), "(kind: \"Enemy\")").unwrap();
        content.scan(&root);
        content.show("gltf");
        content.open_menu("gltf/Enemies.table.ron");
        let texts = (0..3).map(|_| frame(&ctx, &mut content, vec![]).1).last().unwrap();
        for label in ["EDIT", "Open", "Reimport", "Rename"] {
            assert!(has(&texts, label), "{label} in a data table's menu: {texts:?}");
        }
        assert!(!has(&texts, "Import Settings"));

        content.show("");
        content.open_menu("Kitchen");
        let texts = (0..3).map(|_| frame(&ctx, &mut content, vec![]).1).last().unwrap();
        for label in ["FOLDER", "New Folder", "Import Here...", "Rename", "Delete", "ON DISK", "Show in Folder"] {
            assert!(has(&texts, label), "{label} in the folder's menu: {texts:?}");
        }
        assert!(!has(&texts, "Move to"), "dragged, as in Unreal");
        assert!(!has(&texts, "Duplicate"));

        // A click elsewhere closes it.
        let away = egui::pos2(1190.0, 390.0);
        frame(&ctx, &mut content, vec![egui::Event::PointerMoved(away)]);
        let click = egui::Event::PointerButton { pos: away, button: egui::PointerButton::Primary, pressed: true, modifiers: default() };
        frame(&ctx, &mut content, vec![click]);
        assert_eq!(content.menu_open, None);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn cpp_classes_are_listed_placed_and_their_code_opened() {
        use crate::cpp_classes::CppClassEntry;
        let root = assets("classes");
        let mut content = Content::default();
        content.scan(&root);
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let has = |texts: &[(String, egui::Pos2)], label: &str| texts.iter().any(|(t, _)| t.ends_with(label));
        let files = nos_build_tool::ClassFiles {
            header: Some(root.join("Door.h")),
            source: Some(root.join("Door.cpp")),
            parent: Some("nos::Pawn".into()),
        };
        content.classes.entries = vec![CppClassEntry { name: "Door".into(), files, header_shown: "src/Door.h".into() }];

        // Below the assets, only for a game with C++.
        let texts = (0..3).map(|_| frame(&ctx, &mut content, vec![]).1).last().unwrap();
        assert!(!has(&texts, CLASSES_NAME));
        content.show_classes = true;
        let texts = (0..3).map(|_| frame(&ctx, &mut content, vec![]).1).last().unwrap();
        let row = texts.iter().find(|(t, _)| t == CLASSES_NAME).expect("in the tree").1;
        let click = |pressed| egui::Event::PointerButton { pos: row, button: egui::PointerButton::Primary, pressed, modifiers: default() };
        frame(&ctx, &mut content, vec![egui::Event::PointerMoved(row)]);
        frame(&ctx, &mut content, vec![click(true)]);
        let (action, _) = frame(&ctx, &mut content, vec![click(false)]);
        assert_eq!(action, Some(Action::Show(CLASSES_FOLDER.into())));

        // Its classes, a tile each, with their own menu: no Rename or Delete.
        content.show(CLASSES_FOLDER);
        content.open_menu(&class_path("Door"));
        let texts = (0..3).map(|_| frame(&ctx, &mut content, vec![]).1).last().unwrap();
        assert!(has(&texts, "Door"));
        for label in ["USE", "Place in the level", "CODE", "Open Door.h", "Open Door.cpp", "New C++ Class...", "ON DISK", "Show in Folder", "Copy Path"] {
            assert!(has(&texts, label), "{label} in the class's menu: {texts:?}");
        }
        for label in ["Rename", "Duplicate", "Delete", "New Folder"] {
            assert!(!has(&texts, label), "no {label}: {texts:?}");
        }
        content.menu_open = None;
        // Looking for new files keeps it on show; nothing moves into it or out.
        content.scan(&root);
        assert_eq!(content.folder, CLASSES_FOLDER);
        assert!(is_fixed(CLASSES_FOLDER) && is_fixed(&class_path("Door")));
        assert_eq!(shown_name(CLASSES_FOLDER, None), CLASSES_NAME);
        assert_eq!(shown_name(&class_path("Door"), Some(ContentKind::CppClass)), "Door");
        assert!(into_folder(&class_path("Door"), "Meshes").is_none(), "a class dropped on a folder stays");
        assert!(into_folder("Props/Box.glb", "Meshes").is_some());

        // Placed: an Empty with the class, as Create > Custom Scripts adds it.
        let placed = objects_of(&class_path("Door"), false).unwrap();
        assert_eq!(placed.len(), 1);
        assert_eq!((placed[0].name.as_str(), &placed[0].kind), ("Door", &ObjectKind::Empty));
        assert_eq!(placed[0].actor.as_ref().map(|a| a.class.as_str()), Some("Door"));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn menu_rows_are_as_wide_as_the_menu() {
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let mut widths = Vec::new();
        for _ in 0..3 {
            widths.clear();
            let _ = ctx.run(egui::RawInput::default(), |ctx| {
                egui::Area::new("menu".into()).show(ctx, |ui| {
                    ui.set_min_width(260.0);
                    ui.with_layout(egui::Layout::top_down_justified(egui::Align::LEFT), |ui| {
                        for (icon, label, keys, on) in
                            [(icons::PENCIL_SIMPLE, "Rename", "F2", true), (icons::GRAPH, "Where It's Used...", "Alt+Shift+R", false)]
                        {
                            widths.push(theme::menu_row(ui, icon, label, keys, on).rect.width());
                        }
                    });
                });
            });
        }
        assert_eq!(widths[0], widths[1], "{widths:?}");
        assert!(widths[0] >= 260.0, "{widths:?}");
    }

    #[test]
    fn delete_assets_window() {
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let mut content = Content::default();
        content.files = ["models/sofa.glb", "models/bed.glb"]
            .map(|path| ContentEntry { path: path.into(), kind: ContentKind::Model, data_kind: String::new() })
            .to_vec();
        content.scanned = true;
        let used = Referencer::File { path: "levels/A.level.ron".into(), uses: 2 };
        let ask = |users: Vec<Referencer>| Deleting {
            path: "models/sofa.glb".into(),
            files: vec!["models/sofa.glb".into()],
            users,
            replacement: None,
        };
        // Clicks the button with this text; gives what that did.
        let press = |content: &mut Content, text: &str| {
            let texts = (0..3).map(|_| frame(&ctx, content, vec![]).1).last().unwrap();
            let Some(&(_, at)) = texts.iter().find(|(t, _)| t == text) else { return Err(texts) };
            let click = |pressed| egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: default(),
            };
            frame(&ctx, content, vec![egui::Event::PointerMoved(at)]);
            frame(&ctx, content, vec![click(true)]);
            Ok(frame(&ctx, content, vec![click(false)]).0)
        };

        content.deleting = Some(ask(vec![]));
        let confirm = |replace_with: Option<&str>| Action::ConfirmDelete {
            path: "models/sofa.glb".into(),
            replace_with: replace_with.map(str::to_owned),
        };
        assert_eq!(press(&mut content, "Delete").unwrap(), Some(confirm(None)));
        assert!(content.deleting.is_none(), "closed");

        content.deleting = Some(ask(vec![used.clone()]));
        assert!(press(&mut content, "Delete").is_err(), "only Delete Anyway when it's used");
        assert_eq!(press(&mut content, "Delete Anyway").unwrap(), Some(confirm(None)));

        // Replace and Delete needs an asset chosen first.
        content.deleting = Some(ask(vec![used.clone()]));
        assert_eq!(press(&mut content, "Replace and Delete").unwrap(), None);
        content.deleting.as_mut().unwrap().replacement = Some("models/bed.glb".into());
        assert_eq!(press(&mut content, "Replace and Delete").unwrap(), Some(confirm(Some("models/bed.glb"))));

        content.deleting = Some(ask(vec![used]));
        assert_eq!(press(&mut content, "Cancel").unwrap(), None);
        assert!(content.deleting.is_none());
    }
}
