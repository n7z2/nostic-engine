//! Data assets: files of `assets/` that only hold values, each of a *kind* the
//! game declares in code, as Unreal's `UDataAsset` (`UPrimaryDataAsset`) and
//! Unity's `ScriptableObject`: what a thing is called, its picture, its model.
//! Game code writes the kind once and a file per thing; a class has a field
//! taking one, or asks for all of a kind.
//!
//! Rust: a struct that is [`GameData`], added with
//! [`add_data`](DataAppExt::add_data); C++: a struct deriving from
//! `nos::GameData`, listed with `NOS_DATA(...)` in `NOS_GAME_CLASSES`.
//!
//! A file ([`DataAsset`], `Name.data.ron`) has its kind's name and the fields
//! that differ from the kind's defaults. What the code doesn't know (a field or
//! a kind it no longer has) stays in the file and is said in the log.
//!
//! - All are read as play starts, before any class's `on_begin`, and let go of
//!   after the last `on_end`. A file made while playing is there at the next Play.
//! - The game reads them only: nothing writes a file back.
//! - Where files are watched (the editor), one changed while playing is read
//!   again at once (a data table's too), between two frames: the same C++ object gets the new values,
//!   and [`DataRef::get`] gives them in Rust. One that's deleted, can't be read
//!   or has become another kind keeps what it had until play stops.

use std::{
    any::Any,
    collections::{BTreeMap, BTreeSet},
    fmt,
    marker::PhantomData,
    path::{Path, PathBuf},
    sync::Arc,
};

use bevy::{
    asset::{io::Reader, AssetLoader, LoadContext},
    prelude::*,
};
use ron::Value;
use serde::{de::DeserializeOwned, Deserialize, Deserializer, Serialize, Serializer};

use super::{class_name, cpp, field_list, group::DataGroup, ActorContext, ClassFields, FieldList, Fields, StopSet};
use crate::EngineMode;

/// Files end in `.data.ron`.
pub const DATA_EXTENSION: &str = "data.ron";

/// A kind of data a game has files of: a struct with its defaults, no events and
/// no object in the level. Added with [`add_data`](DataAppExt::add_data) under
/// the struct's name. Unreal: a class deriving from `UPrimaryDataAsset`; Unity:
/// a `ScriptableObject`.
///
/// ```ignore
/// #[derive(Default, Serialize, Deserialize, ClassFields)]
/// #[serde(default)]
/// struct Item { name: String, picture: String, weight: f32, opens: DataRef<Lock> }
///
/// impl GameData for Item {
///     fn fields(f: &mut Fields) {
///         f.field("picture").asset(AssetKind::Texture);
///     }
/// }
/// ```
///
/// Its fields are those a class can have ([`FieldValue`](super::FieldValue)),
/// but an object of the level: a file is of no one level.
#[allow(unused_variables)]
pub trait GameData: Default + Serialize + DeserializeOwned + ClassFields + Send + Sync + 'static {
    /// Says more about its fields for the editor, as
    /// [`Actor::fields`](super::Actor::fields). Unreal: the `meta` of each
    /// field's `UPROPERTY`.
    fn fields(f: &mut Fields) {}
}

/// Adds kinds of data to an app, as [`ActorAppExt`](super::ActorAppExt) classes.
pub trait DataAppExt {
    /// Makes a kind of data available to files and the editor, under the
    /// struct's name.
    fn add_data<T: GameData>(&mut self) -> &mut Self;
}

impl DataAppExt for App {
    fn add_data<T: GameData>(&mut self) -> &mut Self {
        let name = class_name::<T>();
        let mut fields = FieldList::of_rust::<T>(&name, T::fields);
        leave_out_objects(&name, &mut fields);
        let make = |fields: &BTreeMap<String, Value>| -> Result<Arc<dyn Any + Send + Sync>, String> {
            if fields.is_empty() {
                return Ok(Arc::new(T::default()));
            }
            let map = fields.iter().map(|(k, v)| (Value::String(k.clone()), v.clone())).collect();
            Value::Map(map).into_rust::<T>().map(|data| Arc::new(data) as _).map_err(|e| e.to_string())
        };
        add_kind(self.world_mut(), name, DataKind { fields, make: Make::Rust(make) });
        self
    }
}

/// Puts a kind of data in the registry; a second of the same name is said, as
/// files of both are read as the last.
pub(crate) fn add_kind(world: &mut World, name: String, kind: DataKind) {
    if world.get_resource_or_init::<DataRegistry>().0.insert(name.clone(), kind).is_some() {
        warn!("The game has two kinds of data called {name}: only the last one added is used");
    }
}

/// A kind of data has no field naming an object of the level (nor an event call,
/// which names one): said, and left out.
pub(crate) fn leave_out_objects(kind: &str, fields: &mut FieldList) {
    let calls = std::mem::take(&mut fields.calls).into_iter().map(|name| (name, String::new()));
    for (name, _) in std::mem::take(&mut fields.objects).into_iter().chain(calls) {
        warn!("Data {kind}: \"{name}\" names an object of the level, which a data file can't; left out");
        fields.defaults.retain(|(n, _)| *n != name);
        fields.arrays.remove(&name);
        fields.info.remove(&name);
    }
}

type MakeRust = fn(&BTreeMap<String, Value>) -> Result<Arc<dyn Any + Send + Sync>, String>;

/// How the data of a kind is made.
pub(crate) enum Make {
    Rust(MakeRust),
    Cpp(cpp::ClassRef),
}

/// A kind of data a game declared: its fields, and how one is made.
pub struct DataKind {
    pub fields: FieldList,
    pub(crate) make: Make,
}

/// Every kind of data the game has, by name.
#[derive(Resource, Default)]
pub struct DataRegistry(pub BTreeMap<String, DataKind>);

/// A data asset's file: its kind, and the fields that differ from that kind's
/// defaults. What the game no longer knows stays in it when it's saved again.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DataAsset {
    pub kind: String,
    #[serde(default)]
    pub fields: BTreeMap<String, Value>,
}

impl DataAsset {
    pub fn new(kind: impl Into<String>) -> Self {
        Self { kind: kind.into(), fields: default() }
    }

    /// From a file's text. One with anything else in it than a kind and fields is
    /// refused, so that isn't lost on saving. What isn't kept: comments and
    /// layout, and a value that's only a word (`Red`), which is read as `()`; a
    /// tool that edits a file keeps them with [`DataText`](super::DataText).
    pub fn from_text(text: &str) -> Result<Self, String> {
        ron::from_str(text).map_err(|e| e.to_string())
    }

    pub fn load(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        Self::from_text(&text).map_err(|e| format!("{}: {e}", path.display()))
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        let config = ron::ser::PrettyConfig::default().struct_names(false);
        let text = ron::ser::to_string_pretty(self, config).map_err(|e| e.to_string())?;
        crate::level::write_safely(path, &text)
    }

    /// Sets a field from text as it would be typed in code: `2.5`, `true`,
    /// `"text"`.
    pub fn set(&mut self, field: &str, value: &str) -> Result<(), String> {
        let value = ron::from_str(value).map_err(|e| e.to_string())?;
        self.fields.insert(field.into(), value);
        Ok(())
    }

    /// Its fields that are text, also in arrays, such as the paths of files.
    pub fn texts_mut(&mut self) -> impl Iterator<Item = &mut String> {
        field_list::texts_mut(&mut self.fields)
    }
}

/// A field naming a data asset of the kind `T`, chosen in the editor (only files
/// of that kind) and saved by its path in `assets/`; also what
/// [`ctx.data()`](ActorContext::data) gives. Unreal: a `UPROPERTY()`
/// `TObjectPtr<UItemData>`; Unity: a field of a `ScriptableObject` class.
///
/// ```ignore
/// #[derive(Component, Default, Serialize, Deserialize, ClassFields)]
/// #[serde(default)]
/// struct Pickup { item: DataRef<Item> }
/// // in an event:
/// if let Some(item) = self.item.get(ctx) { ctx.log().info(&item.name); }
/// ```
pub struct DataRef<T: 'static> {
    path: String,
    kind: PhantomData<fn() -> T>,
}

impl<T: 'static> DataRef<T> {
    /// The data asset of the file `path` (in `assets/`), for a field's default.
    pub fn new(path: impl Into<String>) -> Self {
        Self { path: path.into(), kind: PhantomData }
    }

    /// The file's path in `assets/`; empty for none.
    pub fn path(&self) -> &str {
        &self.path
    }

    /// The file's name without its folder and `.data.ron`, which
    /// `ctx.data().get` finds it by: to keep or send. Unreal: an asset's name.
    pub fn name(&self) -> &str {
        name_of(&self.path)
    }

    /// Whether it names no file.
    pub fn is_none(&self) -> bool {
        self.path.is_empty()
    }
}

impl<T: GameData> DataRef<T> {
    /// Its values as they are now; none if it names no file, or one that isn't
    /// there or is of another kind (the log says so as play starts). Ask again
    /// rather than keep it: a file changed while playing in the editor is seen at
    /// once. Unreal: `TObjectPtr::Get`.
    pub fn get(&self, ctx: &ActorContext) -> Option<Arc<T>> {
        ctx.ecs.get_resource::<DataAssets>()?.get(&self.path)
    }
}

impl<T: 'static> Default for DataRef<T> {
    fn default() -> Self {
        Self::new("")
    }
}

impl<T: 'static> Clone for DataRef<T> {
    fn clone(&self) -> Self {
        Self::new(self.path.clone())
    }
}

impl<T: 'static> PartialEq for DataRef<T> {
    fn eq(&self, other: &Self) -> bool {
        self.path == other.path
    }
}

impl<T: 'static> Eq for DataRef<T> {}

impl<T: 'static> fmt::Debug for DataRef<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("DataRef").field(&self.path).finish()
    }
}

/// Written as its path, as levels save it.
impl<T: 'static> Serialize for DataRef<T> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.path)
    }
}

impl<'de, T: 'static> Deserialize<'de> for DataRef<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer).map(Self::new)
    }
}

fn name_of(path: &str) -> &str {
    name_without(path, DATA_EXTENSION)
}

/// The file's name of `path` without its folder and `.` `ending` (in any case):
/// "Tape" for "Items/Tape.data.ron".
pub(crate) fn name_without<'a>(path: &'a str, ending: &str) -> &'a str {
    let file = path.rsplit('/').next().unwrap_or(path);
    let name = file.len().checked_sub(ending.len() + 1);
    let has = |at: &usize| file.get(*at..).is_some_and(|rest| rest.len() == ending.len() + 1 && rest.starts_with('.') && rest[1..].eq_ignore_ascii_case(ending));
    name.filter(has).map_or(file, |at| &file[..at])
}

/// One data asset's values, or one row's of a [table](super::tables), while playing.
pub(crate) enum Data {
    Rust(Arc<dyn Any + Send + Sync>),
    Cpp(cpp::CppData),
}

impl Data {
    /// One of the kind `kind` with `fields` (those [`known_fields`] kept); a C++ one
    /// gets its values with [`fill`].
    pub(crate) fn make(kind: &DataKind, fields: &BTreeMap<String, Value>) -> Result<Self, String> {
        match &kind.make {
            Make::Rust(make) => make(fields).map(Data::Rust),
            Make::Cpp(class) => cpp::CppData::new(class).map(Data::Cpp),
        }
    }

    /// Its values, if it's of the Rust kind `T`.
    pub(crate) fn rust<T: GameData>(&self) -> Option<Arc<T>> {
        match self {
            Data::Rust(data) => data.clone().downcast::<T>().ok(),
            Data::Cpp(_) => None,
        }
    }

    /// Whether it's of the Rust kind `T`.
    pub(crate) fn is_rust<T: GameData>(&self) -> bool {
        matches!(self, Data::Rust(data) if data.is::<T>())
    }

    /// The C++ object, if it's of the kind with the table `kind` (of the same
    /// library): what C++ may read as that struct.
    pub(crate) fn cpp(&self, kind: *const cpp::NosClass) -> Option<*const std::ffi::c_void> {
        match self {
            Data::Cpp(data) if std::ptr::eq(data.table(), kind) => Some(data.ptr()),
            _ => None,
        }
    }
}

struct Loaded {
    kind: String,
    data: Data,
}

/// The data assets read for this play, by their path in `assets/` (with `/`s);
/// none while editing. Unreal: what its `UAssetManager` has loaded.
#[derive(Resource, Default)]
pub struct DataAssets {
    root: Option<PathBuf>,
    /// Texts read instead of the files at these paths ([`Self::read_instead`]).
    instead: BTreeMap<String, String>,
    loaded: BTreeMap<String, Loaded>,
    /// Keeps Bevy telling when one of the files changes, where files are watched.
    watched: Vec<Handle<DataFile>>,
}

impl DataAssets {
    /// Reads them from `folder` instead of the game's `assets/`, from the next
    /// play: for tests and tools.
    pub fn read_from(&mut self, folder: impl Into<PathBuf>) {
        self.root = Some(folder.into());
    }

    /// From the next play on, reads each data asset, [data table](super::DataTable) and
    /// [curve](crate::curve::Curve) of `texts` (by its path in `assets/`) from the text given, not from its file:
    /// what a tool has changed and not saved yet. Empty: all from their files again.
    pub fn read_instead(&mut self, texts: BTreeMap<String, String>) {
        self.instead = texts;
    }

    /// The texts last given to [`Self::read_instead`].
    pub fn read_instead_of_files(&self) -> &BTreeMap<String, String> {
        &self.instead
    }

    /// The values of the Rust kind `T` at `path`, for a Bevy system, which has no
    /// [`ActorContext`]; classes ask their [`DataRef`]s.
    pub fn get<T: GameData>(&self, path: &str) -> Option<Arc<T>> {
        self.loaded.get(path)?.data.rust::<T>()
    }

    /// Where they're read from: the game's `assets/`, or what [`Self::read_from`] said.
    pub fn folder(&self) -> PathBuf {
        self.root.clone().unwrap_or_else(crate::asset_root)
    }

    /// The paths of the kind of data `is` says yes to, in order.
    fn paths(&self, is: impl Fn(&Loaded) -> bool) -> impl Iterator<Item = &String> {
        self.loaded.iter().filter(move |(_, loaded)| is(loaded)).map(|(path, _)| path)
    }

    /// The C++ data at `path`, if it's of the kind `kind` (its table, of the same
    /// library): what C++ may read as that struct.
    pub(crate) fn cpp_data(&self, path: &str, kind: *const cpp::NosClass) -> Option<*const std::ffi::c_void> {
        self.loaded.get(path)?.data.cpp(kind)
    }

    /// What's wrong with the data assets `values` name in `fields`: each that
    /// isn't there or is of another kind.
    fn wrong_names(&self, fields: &FieldList, values: &BTreeMap<String, Value>) -> Vec<String> {
        let mut wrong = Vec::new();
        for (field, kind) in &fields.data {
            // A path given by the code's default counts too.
            let Some(value) = values.get(field).or_else(|| fields.default_of(field)) else { continue };
            for path in field_list::value_texts_mut(&mut value.clone()).filter(|path| !path.is_empty()) {
                match self.loaded.get(path) {
                    None => wrong.push(format!("{field} names \"{path}\", which isn't a data file that could be read")),
                    Some(loaded) if loaded.kind != *kind => {
                        wrong.push(format!("{field} names \"{path}\", which is a {}, not a {kind}", loaded.kind));
                    }
                    _ => {}
                }
            }
        }
        wrong
    }
}

/// Says in the log which data assets the fields `values` of `owner`'s class name
/// that aren't there.
pub(crate) fn warn_wrong_names(world: &World, owner: Entity, values: &super::ActorData) {
    let (Some(assets), Some(classes)) = (world.get_resource::<DataAssets>(), world.get_resource::<super::ActorRegistry>()) else {
        return;
    };
    let Some(class) = classes.0.get(&values.class).filter(|class| !class.data.is_empty()) else { return };
    for wrong in assets.wrong_names(class, &values.fields) {
        let name = world.get::<Name>(owner).map_or("", |name| name.as_str());
        warn!("{} on \"{name}\": {wrong}", values.class);
    }
}

/// Reads the game's data assets for each play; [`ActorPlugin`](super::ActorPlugin)
/// brings it.
pub struct DataPlugin;

impl Plugin for DataPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<DataRegistry>()
            .init_resource::<DataAssets>()
            .init_resource::<super::tables::DataTables>()
            .init_resource::<super::curves::Curves>()
            // Tables after the data assets, which their rows may name.
            .add_systems(OnEnter(EngineMode::Playing), ((read_all, super::tables::read_all).chain(), super::curves::read_all))
            .add_systems(OnExit(EngineMode::Playing), (let_go, super::tables::let_go, super::curves::let_go).in_set(StopSet::Restore));
        if app.world().contains_resource::<AssetServer>() {
            app.init_asset::<DataFile>()
                .register_asset_loader(DataFileLoader)
                .add_systems(PreUpdate, read_changed.run_if(in_state(EngineMode::Playing)));
        }
    }
}

/// Whether `path` ends in `.` and `ending`, in any case: "Tape.DATA.ron" in `data.ron`.
pub(crate) fn ends_in(path: &str, ending: &str) -> bool {
    path.to_ascii_lowercase().ends_with(&format!(".{}", ending.to_ascii_lowercase()))
}

/// Every file under `folder` whose name ends in `.` and `ending` (in any case), by its
/// path there with `/`s: the data assets, the tables, the curves.
pub(crate) fn files_under(folder: &Path, ending: &str) -> Vec<String> {
    let mut files = Vec::new();
    let mut folders = vec![(folder.to_path_buf(), String::new())];
    while let Some((folder, at)) = folders.pop() {
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let path = format!("{at}{name}");
            if name.starts_with('.') {
                continue; // hidden, as the editor's Assets leaves it out
            }
            // As the editor's Assets: a folder linked to another place too, and
            // the ending in any case.
            if entry.path().is_dir() {
                folders.push((entry.path(), path + "/"));
            } else if ends_in(&name, ending) {
                files.push(path);
            }
        }
    }
    files.sort();
    files
}

/// Reads every data asset, as play starts. All are made before any is filled in,
/// so one can name another, whichever is first, and each other too.
fn read_all(world: &mut World) {
    world.resource_scope(|world, mut assets: Mut<DataAssets>| {
        let registry = world.resource::<DataRegistry>();
        let folder = assets.folder();
        assets.loaded.clear();
        let mut read = Vec::new();
        // (A table's text given instead is the tables' to read.)
        let given = assets.instead.keys().filter(|path| ends_in(path, DATA_EXTENSION)).cloned();
        let files: BTreeSet<String> = files_under(&folder, DATA_EXTENSION).into_iter().chain(given).collect();
        for path in files {
            let asset = match assets.instead.get(&path) {
                Some(text) => DataAsset::from_text(text).map_err(|why| format!("{path}: {why}")),
                None => DataAsset::load(&folder.join(&path)),
            };
            let asset = match asset {
                Ok(asset) => asset,
                Err(why) => {
                    error!("Data file left out, it can't be read: {why}");
                    continue;
                }
            };
            let Some(kind) = registry.0.get(&asset.kind) else {
                warn!("Data file {path}: the game has no kind of data \"{}\"; its file stays as it is", asset.kind);
                continue;
            };
            let fields = known_fields(&format!("Data file {path}"), &asset.kind, &asset.fields, kind);
            match Data::make(kind, &fields) {
                Ok(data) => {
                    assets.loaded.insert(path.clone(), Loaded { kind: asset.kind, data });
                    read.push((path, fields));
                }
                Err(why) => error!("Data file {path} left out: {why}"),
            }
        }
        for (path, fields) in &read {
            fill_in(&assets, registry, path, fields);
        }
        let Some(server) = world.get_resource::<AssetServer>().filter(|server| server.watching_for_changes()) else { return };
        assets.watched = read.iter().map(|(path, _)| server.load(PathBuf::from(path))).collect();
    });
}

/// The fields of `given` the kind `kind` (called `kind_name`) has, of the right
/// kind of value; the others said in the log after `what` ("Data file Items/Tape.data.ron").
pub(crate) fn known_fields(what: &str, kind_name: &str, given: &BTreeMap<String, Value>, kind: &DataKind) -> BTreeMap<String, Value> {
    let mut fields = given.clone();
    fields.retain(|name, value| {
        let fits = kind.fields.fits(name, value);
        if !fits && kind.fields.has(name) {
            warn!("{what}: \"{name}\" is the wrong kind of value; the default is used, the file stays as it is");
        } else if !fits {
            warn!("{what}: {kind_name} has no \"{name}\"; the file stays as it is");
        }
        fits
    });
    fields
}

/// The values of the C++ data at `path`, with the data assets it names; what
/// any names wrongly is said in the log.
fn fill_in(assets: &DataAssets, registry: &DataRegistry, path: &str, fields: &BTreeMap<String, Value>) {
    let Some(loaded) = assets.loaded.get(path) else { return };
    let Some(kind) = registry.0.get(&loaded.kind) else { return };
    fill(&format!("Data file {path}"), &loaded.data, kind, fields, assets);
}

/// Gives C++ `data` of `kind` its values, `fields` and the defaults, with the data
/// assets they name; what they name wrongly is said in the log after `what`.
pub(crate) fn fill(what: &str, data: &Data, kind: &DataKind, fields: &BTreeMap<String, Value>, assets: &DataAssets) {
    if let Data::Cpp(data) = data {
        data.fill(&kind.fields, fields, assets);
    }
    for wrong in assets.wrong_names(&kind.fields, fields) {
        warn!("{what}: {wrong}");
    }
}

/// After the last `on_end`: with them, the last of the game's C++ library may go.
fn let_go(mut assets: ResMut<DataAssets>) {
    assets.loaded.clear();
    assets.watched.clear();
}

/// Gives the data asset `path` (in `assets/`), changed while playing, the values
/// its file's `text` says now; nothing while editing. What it can't be leaves it
/// as it was, said in the log. For tools that change the files: one saved with
/// [`DataAsset::save`] is renamed into place, which the file watcher doesn't see;
/// also a text that isn't saved yet.
pub fn read_data_again(world: &mut World, path: &str, text: &str) {
    world.resource_scope(|world, mut assets: Mut<DataAssets>| {
        let registry = world.resource::<DataRegistry>();
        let Some(loaded) = assets.loaded.get_mut(path) else { return };
        let asset = match DataAsset::from_text(text) {
            Ok(asset) => asset,
            Err(why) => {
                error!("Data file {path} can't be read as it is now, and stays as it was: {why}");
                return;
            }
        };
        let Some(kind) = registry.0.get(&asset.kind).filter(|_| asset.kind == loaded.kind) else {
            warn!("Data file {path} is a {} now: it stays the {} it was until play stops", asset.kind, loaded.kind);
            return;
        };
        let fields = known_fields(&format!("Data file {path}"), &asset.kind, &asset.fields, kind);
        if let Make::Rust(make) = &kind.make {
            match make(&fields) {
                Ok(data) => loaded.data = Data::Rust(data),
                Err(why) => {
                    error!("Data file {path} stays as it was: {why}");
                    return;
                }
            }
        }
        fill_in(&assets, registry, path, &fields);
        info!("Data file {path} read again");
    });
}

/// A data asset's, a [table](super::DataTable)'s, a curve's or a physics material's file as
/// Bevy watches it.
#[derive(Asset, TypePath)]
pub(crate) struct DataFile(String);

#[derive(Default)]
struct DataFileLoader;

impl AssetLoader for DataFileLoader {
    type Asset = DataFile;
    type Settings = ();
    type Error = std::io::Error;

    async fn load(&self, reader: &mut dyn Reader, _: &(), _: &mut LoadContext<'_>) -> Result<DataFile, Self::Error> {
        let mut bytes = Vec::new();
        reader.read_to_end(&mut bytes).await?;
        Ok(DataFile(String::from_utf8_lossy(&bytes).into_owned()))
    }

    fn extensions(&self) -> &[&str] {
        &[DATA_EXTENSION, super::TABLE_EXTENSION, crate::curve::CURVE_EXTENSION, crate::physics::material::PHYSICS_MATERIAL_EXTENSION]
    }
}

/// Before the frame's events, so no class is in the middle of reading one.
fn read_changed(world: &mut World, mut read: Local<bevy::ecs::event::EventCursor<AssetEvent<DataFile>>>) {
    let changed: Vec<(String, String)> = {
        let events = world.resource::<Events<AssetEvent<DataFile>>>();
        let (files, server) = (world.resource::<Assets<DataFile>>(), world.resource::<AssetServer>());
        let text = |event: &AssetEvent<DataFile>| match event {
            AssetEvent::Modified { id } => {
                let path = server.get_path(*id)?.path().to_string_lossy().replace('\\', "/");
                Some((path, files.get(*id)?.0.clone()))
            }
            _ => None,
        };
        read.read(events).filter_map(text).collect()
    };
    for (path, text) in changed {
        if ends_in(&path, super::TABLE_EXTENSION) {
            super::tables::read_table_again(world, &path, &text);
        } else if ends_in(&path, crate::curve::CURVE_EXTENSION) {
            super::curves::read_curve_again(world, &path, &text);
        } else if ends_in(&path, crate::physics::material::PHYSICS_MATERIAL_EXTENSION) {
            crate::physics::material::read_physics_material_again(world, &path, &text);
        } else {
            read_data_again(world, &path, &text);
        }
    }
}

/// The path of the data asset `name` says (its path in `assets/`, or its file's
/// name) among those `is` says yes to; "" if there's none, said in the actor's log
/// with `kind`, what it looked for. Of several of one name the first by path, said too.
fn find(ctx: &mut ActorContext, name: &str, kind: &str, is: impl Fn(&Loaded) -> bool) -> String {
    let name = name.trim().replace('\\', "/");
    if name.is_empty() {
        return name;
    }
    let found: Vec<String> = match ctx.ecs.get_resource::<DataAssets>() {
        Some(assets) if assets.loaded.get(&name).is_some_and(&is) => return name,
        Some(assets) => assets.paths(is).filter(|path| name_of(path) == name).cloned().collect(),
        None => Vec::new(),
    };
    match found.len() {
        0 => ctx.log().warning(&format!("data.get: there's no {kind} called \"{name}\"")),
        1 => {}
        n => ctx.log().warning(&format!("data.get: {n} {kind} files are called \"{name}\": the first is used, {}", found[0])),
    }
    found.into_iter().next().unwrap_or_default()
}

fn is_rust<T: GameData>(loaded: &Loaded) -> bool {
    loaded.data.is_rust::<T>()
}

fn is_cpp(kind: *const cpp::NosClass) -> impl Fn(&Loaded) -> bool {
    move |loaded| loaded.data.cpp(kind).is_some()
}

/// `data.get` for C++: the path of `name`, of the kind with the table `kind`.
pub(crate) fn find_cpp(ctx: &mut ActorContext, name: &str, kind: *const cpp::NosClass, kind_name: &str) -> String {
    find(ctx, name, kind_name, is_cpp(kind))
}

/// `data.all` for C++: the paths, in order.
pub(crate) fn all_cpp<'a>(ctx: &'a ActorContext, kind: *const cpp::NosClass) -> impl Iterator<Item = &'a String> {
    ctx.ecs.get_resource::<DataAssets>().into_iter().flat_map(move |assets| assets.paths(is_cpp(kind)))
}

impl DataGroup<'_, '_> {
    /// The data asset of the kind `T` called `name`: its file's path in `assets/`
    /// (`"Items/Tape.data.ron"`) or only its name (`"Tape"`). None
    /// ([`DataRef::is_none`]), and a warning in the log, if there's no such one;
    /// of several of one name, the first by path (and a warning). Its values:
    /// [`DataRef::get`]. Unreal: `UAssetManager::GetPrimaryAssetObject`.
    pub fn get<T: GameData>(self, name: &str) -> DataRef<T> {
        DataRef::new(find(self.ctx, name, &class_name::<T>(), is_rust::<T>))
    }

    /// Every data asset of the kind `T`, by path. Unreal:
    /// `UAssetManager::GetPrimaryAssetIdList`.
    pub fn all<T: GameData>(self) -> Vec<DataRef<T>> {
        let Some(assets) = self.ctx.ecs.get_resource::<DataAssets>() else { return Vec::new() };
        assets.paths(is_rust::<T>).map(DataRef::new).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        actor::{Actor, ActorAppExt, ActorData, AssetKind, FieldKind, ObjectRef},
        level::{spawn_object, LevelObjectData, ObjectKind},
        testing::{run, stop, test_app},
    };

    /// What a thing the player can carry is, as a game would declare it.
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ClassFields)]
    #[serde(default)]
    struct Item {
        /// As the player reads it.
        name: String,
        weight: f32,
        count: i32,
        rare: bool,
        picture: String,
        notes: Vec<String>,
        /// What it opens.
        opens: DataRef<Lock>,
        goes_with: Vec<DataRef<Item>>,
    }

    impl Default for Item {
        fn default() -> Self {
            Self {
                name: "Thing".into(),
                weight: 1.5,
                count: 1,
                rare: false,
                picture: default(),
                notes: default(),
                opens: default(),
                goes_with: default(),
            }
        }
    }

    impl GameData for Item {
        fn fields(f: &mut Fields) {
            f.field("picture").asset(AssetKind::Texture);
        }
    }

    #[derive(Default, Serialize, Deserialize, ClassFields)]
    #[serde(default)]
    struct Lock {
        code: i32,
        /// Not for a data asset.
        door: ObjectRef,
        key: DataRef<Item>,
    }

    impl GameData for Lock {}

    /// What [`Pickup`] read.
    #[derive(Resource, Default)]
    struct Log(Vec<String>);

    #[derive(Component, Serialize, Deserialize, ClassFields)]
    #[serde(default)]
    struct Pickup {
        item: DataRef<Item>,
        #[serde(rename = "spares")]
        more: Vec<DataRef<Item>>,
        usual: DataRef<Item>,
    }

    impl Default for Pickup {
        fn default() -> Self {
            Self { item: default(), more: default(), usual: DataRef::new("Items/Tape.data.ron") }
        }
    }

    impl Actor for Pickup {
        fn on_begin(&mut self, ctx: &mut ActorContext) {
            let names: Vec<String> = [&self.item, &self.usual]
                .into_iter()
                .chain(&self.more)
                .map(|item| item.get(ctx).map_or("none".into(), |item| item.name.clone()))
                .collect();
            let all: Vec<String> = ctx.data().all::<Item>().iter().map(|item| item.name().to_owned()).collect();
            ctx.ecs.resource_mut::<Log>().0.push(format!("{} | {}", names.join(" "), all.join(" ")));
        }

        fn on_end(&mut self, ctx: &mut ActorContext) {
            let still = self.usual.get(ctx).is_some();
            ctx.ecs.resource_mut::<Log>().0.push(format!("end, readable: {still}"));
        }
    }

    /// A folder of its own for a test's data files, gone with it.
    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let folder = std::env::temp_dir().join(format!("nos_data_{name}_{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&folder);
            std::fs::create_dir_all(&folder).unwrap();
            Self(folder)
        }

        fn write(&self, path: &str, text: &str) {
            let file = self.0.join(path);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, text).unwrap();
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn app(folder: &Folder) -> App {
        let mut app = test_app(60.0);
        app.init_resource::<Log>().add_data::<Item>().add_data::<Lock>().add_actor::<Pickup>();
        app.world_mut().resource_mut::<DataAssets>().read_from(&folder.0);
        app
    }

    const TAPE: &str = r#"(kind: "Item", fields: {"name": "Tape", "goes_with": ["Items/Key.data.ron"]})"#;
    const KEY: &str = r#"(kind: "Item", fields: {"name": "Key", "weight": 0.1, "opens": "Locks/Hall.data.ron"})"#;
    const HALL: &str = r#"(kind: "Lock", fields: {"code": 427, "key": "Items/Key.data.ron"})"#;

    #[test]
    fn a_kinds_fields_are_known_as_a_classs() {
        let mut app = App::new();
        app.add_data::<Item>().add_data::<Lock>();
        let registry = app.world().resource::<DataRegistry>();
        let item = &registry.0["Item"].fields;
        assert_eq!(item.default_of("weight"), Some(&Value::Number(1.5.into())));
        assert_eq!(item.info("name").tooltip, "As the player reads it.");
        assert_eq!(item.info("picture").asset, Some(AssetKind::Texture));
        assert_eq!(item.arrays["notes"], FieldKind::Text);
        assert_eq!((item.arrays["goes_with"], item.data["goes_with"].as_str()), (FieldKind::Data, "Item"));
        assert_eq!(item.data["opens"], "Lock");
        assert_eq!(item.default_of("opens"), Some(&Value::String(String::new())), "none, saved as a path");
        let lock = &registry.0["Lock"].fields;
        assert!(!lock.has("door") && lock.objects.is_empty() && lock.info("door").tooltip.is_empty(), "an object is left out");
    }

    #[test]
    fn a_file_keeps_what_the_game_no_longer_knows() {
        let folder = Folder::new("file");
        let file = folder.0.join("Items/Tape.data.ron");
        let mut tape = DataAsset::new("Item");
        for (field, value) in [("name", r#""Tape""#), ("gone_field", "(1, 2.5)"), ("notes", r#"["a", "b"]"#)] {
            tape.set(field, value).unwrap();
        }
        tape.save(&file).unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.contains(r#"kind: "Item""#) && text.contains(r#""gone_field": ["#), "{text}");
        let mut read = DataAsset::load(&file).unwrap();
        assert_eq!(read, tape);
        assert_eq!(read.texts_mut().count(), 3);
        // Text it doesn't understand is refused, never saved over.
        assert!(DataAsset::from_text(r#"(kind: "Item", fields: {}, more: 1)"#).is_err());
        assert!(DataAsset::from_text(r#"(fields: {})"#).is_err());
        assert_eq!(DataAsset::from_text(r#"(kind: "Item")"#), Ok(DataAsset::new("Item")));
    }

    #[test]
    fn classes_read_data_assets_by_field_name_and_kind() {
        let folder = Folder::new("read");
        folder.write("Items/Tape.data.ron", TAPE);
        folder.write("Items/Key.data.ron", KEY);
        folder.write("Locks/Hall.data.ron", HALL);
        folder.write("Locks/Key.DATA.Ron", r#"(kind: "Lock")"#);
        folder.write("Old/Map.data.ron", r#"(kind: "Map", fields: {"size": 3})"#);
        folder.write("Old/Broken.data.ron", "(kind: ");
        folder.write(".hidden/Not.data.ron", TAPE);
        folder.write("Old/Wrong.data.ron", r#"(kind: "Item", fields: {"weight": "heavy", "name": "Wrong", "gone": 1})"#);
        let mut app = app(&folder);
        let mut pickup = ActorData::new("Pickup");
        pickup.set("item", r#""Items/Key.data.ron""#).unwrap();
        // One that isn't there, one of another kind, none.
        pickup.set("spares", r#"["Gone.data.ron", "Locks/Hall.data.ron", "", "Old/Wrong.data.ron"]"#).unwrap();
        let data = LevelObjectData::new("Pickup", Transform::IDENTITY, ObjectKind::Empty).with_actor(pickup.clone());
        let pickup_entity = spawn_object(app.world_mut(), &data);
        run(&mut app, 0.1);
        let log = app.world().resource::<Log>().0.clone();
        assert_eq!(log, ["Key Tape none none none Wrong | Key Tape Wrong"]);

        let assets = app.world().resource::<DataAssets>();
        let registry = app.world().resource::<crate::actor::ActorRegistry>();
        let wrong = assets.wrong_names(&registry.0["Pickup"], &pickup.fields);
        assert_eq!(wrong.len(), 2, "{wrong:?}");
        assert!(wrong[0].contains("Gone.data.ron") && wrong[1].contains("is a Lock, not a Item"), "{wrong:?}");

        let mut ctx = ActorContext { ecs: app.world_mut(), entity: pickup_entity };
        assert_eq!(ctx.data().get::<Item>("Key").path(), "Items/Key.data.ron", "the Item, not the Lock of that name");
        assert_eq!(ctx.data().get::<Lock>("Key").path(), "Locks/Key.DATA.Ron", "the ending in any case");
        assert_eq!(ctx.data().get::<Item>(r"Items\Tape.data.ron").name(), "Tape");
        assert!(ctx.data().get::<Item>("Map").is_none() && ctx.data().get::<Item>("").is_none());
        // One names another, and they each other.
        let key = ctx.data().get::<Item>("Key").get(&ctx).unwrap();
        let hall = key.opens.get(&ctx).unwrap();
        assert_eq!((hall.code, hall.key.get(&ctx).unwrap()), (427, key.clone()));
        assert_eq!((key.weight, key.count), (0.1, 1), "the rest by default");
        let wrong = ctx.data().get::<Item>("Wrong").get(&ctx).unwrap();
        assert_eq!(wrong.weight, 1.5, "the wrong kind of value: the default");

        stop(&mut app);
        assert_eq!(app.world().resource::<Log>().0.last().unwrap(), "end, readable: true");
        assert!(app.world().resource::<DataAssets>().loaded.is_empty(), "none while editing");
        let left = std::fs::read_to_string(folder.0.join("Old/Wrong.data.ron")).unwrap();
        assert!(left.contains("heavy") && left.contains("gone"), "nothing is written");
    }

    #[test]
    fn a_file_changed_while_playing_is_seen_or_kept_as_it_was() {
        let folder = Folder::new("again");
        folder.write("Items/Tape.data.ron", TAPE);
        folder.write("Items/Key.data.ron", KEY);
        let mut app = app(&folder);
        run(&mut app, 0.05);
        let entity = app.world_mut().spawn_empty().id();
        let tape = |app: &mut App| {
            let ctx = ActorContext { ecs: app.world_mut(), entity };
            DataRef::<Item>::new("Items/Tape.data.ron").get(&ctx).unwrap()
        };
        let before = tape(&mut app);
        let now = r#"(kind: "Item", fields: {"weight": 9, "opens": "Nowhere.data.ron"})"#;
        read_data_again(app.world_mut(), "Items/Tape.data.ron", now);
        let after = tape(&mut app);
        assert_eq!((after.name.as_str(), after.weight, after.goes_with.len()), ("Thing", 9.0, 0), "what it lost is the default again");
        assert_eq!(before.name, "Tape", "one kept is as it was");
        for wrong in ["(kind: \"Item\", fie", r#"(kind: "Lock")"#, r#"(kind: "Gone")"#] {
            read_data_again(app.world_mut(), "Items/Tape.data.ron", wrong);
            assert_eq!(tape(&mut app), after, "{wrong}: as it was");
        }
        read_data_again(app.world_mut(), "Items/New.data.ron", TAPE);
        assert_eq!(app.world().resource::<DataAssets>().loaded.len(), 2, "a new one is there at the next play");
    }

    #[test]
    fn a_text_not_saved_yet_is_read_instead_of_its_file() {
        let folder = Folder::new("instead");
        folder.write("Items/Tape.data.ron", TAPE);
        folder.write("Items/Key.data.ron", KEY);
        let mut app = app(&folder);
        let texts = [("Items/Tape.data.ron", r#"(kind: "Item", fields: {"name": "New"})"#), ("Items/Made.data.ron", KEY), ("Items/Key.data.ron", "(kind: ")];
        let texts = texts.map(|(path, text)| (path.to_owned(), text.to_owned()));
        app.world_mut().resource_mut::<DataAssets>().read_instead(BTreeMap::from(texts));
        run(&mut app, 0.05);
        let entity = app.world_mut().spawn_empty().id();
        let names = |app: &mut App| -> Vec<String> {
            let mut ctx = ActorContext { ecs: app.world_mut(), entity };
            let all = ctx.data().all::<Item>();
            all.iter().map(|item| item.get(&ctx).unwrap().name.clone()).collect()
        };
        assert_eq!(names(&mut app), ["Key", "New"], "one with no file yet too; one that can't be read is said");
        stop(&mut app);
        app.world_mut().resource_mut::<DataAssets>().read_instead(default());
        app.world_mut().resource_mut::<NextState<EngineMode>>().set(EngineMode::Playing);
        app.update();
        app.update();
        assert_eq!(names(&mut app), ["Key", "Tape"], "from the files again");
        assert_eq!(std::fs::read_to_string(folder.0.join("Items/Tape.data.ron")).unwrap(), TAPE);
    }

    #[test]
    fn many_files_are_read_fast() {
        let folder = Folder::new("many");
        for i in 0..500 {
            folder.write(&format!("Items/{}/Item {i}.data.ron", i % 10), TAPE);
        }
        let mut app = app(&folder);
        let start = std::time::Instant::now();
        app.update();
        let took = start.elapsed();
        assert_eq!(app.world().resource::<DataAssets>().loaded.len(), 500);
        eprintln!("500 data files read in {took:?}");
        assert!(took.as_secs_f32() < 5.0, "{took:?}");
    }
}
